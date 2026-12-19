//! What a page waits for, and a host that never answers.
//!
//! A page's first script from a host that takes no connection holds the
//! page white until the kernel gives the connection up, minutes later, and
//! nothing says why. WebKit's own patience cannot be set and one request in
//! flight cannot be taken back, but every request passes the page process
//! extension before it leaves, and a connection of our own can be tried with
//! our own deadline. So:
//!
//! - each view keeps the resources it began and has not ended ([`Waits`]);
//! - one pending [`SAY_AFTER`] while the document is still not parsed is
//!   told to the program: the page waits for that host;
//! - one pending [`PROBE_AFTER`] has its host tried by us ([`probe`]). A
//!   host that answers, or says no at once, is WebKit's to wait for: slow is
//!   not gone. One that takes no connection is not answering;
//! - such a host goes on the list the extension refuses ([`Silent`]) for
//!   [`SILENT_FOR`], and the page held up by it is loaded again, once, so it
//!   goes on without it. Not a page that came by a form sent (it would be
//!   sent twice): that is offered. Never a page already parsed: it can be
//!   read and typed in, and a reload would take the typing.

use std::time::{Duration, Instant};

/// A resource pending this long, the document not yet parsed: the page is
/// said to wait for its host.
pub const SAY_AFTER: Duration = Duration::from_secs(3);
/// Pending this long: its host is tried.
pub const PROBE_AFTER: Duration = Duration::from_secs(5);
/// The most a try takes.
pub const PROBE_FOR: Duration = Duration::from_secs(3);
/// How long a host found not answering is refused before it is tried again.
pub const SILENT_FOR: Duration = Duration::from_secs(600);

/// A web address's host (lowercase, without a trailing dot) and port; None
/// for what is not fetched from a host over http or https.
pub fn host_port(url: &str) -> Option<(String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let default = match scheme.to_ascii_lowercase().as_str() {
        "https" | "wss" => 443,
        "http" | "ws" => 80,
        _ => return None,
    };
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, after) = v6.split_once(']')?;
        (h, after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        }
    };
    let port = match port {
        Some(p) => p.parse().ok()?,
        None => default,
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some((host, port))
}

/// What to do about a page held up by a host found not answering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Load the page again: it goes on without the host.
    Reload,
    /// Offer to (the page came by a form sent).
    Offer,
    /// Nothing: the page is parsed, or was loaded again for this host already.
    Nothing,
}

#[derive(Debug)]
struct Pending {
    id: usize,
    host: String,
    port: u16,
    since: Instant,
}

/// One view's page: what it has begun and not ended.
#[derive(Debug, Default)]
pub struct Waits {
    pending: Vec<Pending>,
    loading: bool,
    /// The document is parsed (the extension's word).
    parsed: bool,
    page_host: String,
    /// The page came by a form sent.
    form: bool,
    /// Hosts tried during this page's load (not tried twice in one).
    tried: Vec<String>,
    /// The page's address and the hosts it was loaded again for: once each.
    again: (String, Vec<String>),
}

impl Waits {
    /// A page begins loading at `uri`; `form`: by a form sent.
    pub fn load_started(&mut self, uri: &str, form: bool) {
        self.pending.clear();
        self.loading = true;
        self.parsed = false;
        self.form = form;
        self.tried.clear();
        self.page_host = host_port(uri).map(|(h, _)| h).unwrap_or_default();
        if self.again.0 != uri {
            self.again = (uri.to_string(), Vec::new());
        }
    }

    /// The page came by a form sent: it is not loaded again unasked.
    pub fn form_sent(&mut self) {
        self.form = true;
    }

    /// The load ended, well or not.
    pub fn load_ended(&mut self) {
        self.loading = false;
    }

    /// The document is parsed.
    pub fn parsed(&mut self) {
        self.parsed = true;
    }

    /// Resource `id` began, from `url`.
    pub fn began(&mut self, id: usize, url: &str, now: Instant) {
        self.pending.retain(|p| p.id != id);
        if let Some((host, port)) = host_port(url) {
            self.pending.push(Pending { id, host, port, since: now });
        }
    }

    /// Resource `id` ended, loaded or failed.
    pub fn ended(&mut self, id: usize) {
        self.pending.retain(|p| p.id != id);
    }

    fn held_up(&self) -> bool {
        self.loading && !self.parsed
    }

    /// The pending resource a held-up page has waited longest for, if that
    /// is `least` or more: not the page's own host (its own load is the
    /// ordinary wait, with the ordinary failure).
    fn oldest(&self, now: Instant, least: Duration) -> Option<&Pending> {
        if !self.held_up() {
            return None;
        }
        self.pending
            .iter()
            .filter(|p| p.host != self.page_host && now.saturating_duration_since(p.since) >= least)
            .min_by_key(|p| p.since)
    }

    fn oldest_untried(&self, now: Instant) -> Option<&Pending> {
        if !self.held_up() {
            return None;
        }
        self.pending
            .iter()
            .filter(|p| p.host != self.page_host && now.saturating_duration_since(p.since) >= PROBE_AFTER)
            .filter(|p| !self.tried.contains(&p.host))
            .min_by_key(|p| p.since)
    }

    /// The host the page is waiting for, to be said.
    pub fn waiting_for(&self, now: Instant) -> Option<&str> {
        self.oldest(now, SAY_AFTER).map(|p| p.host.as_str())
    }

    /// A host to try now (and not again during this load).
    pub fn to_probe(&mut self, now: Instant) -> Option<(String, u16)> {
        let p = self.oldest_untried(now)?;
        let found = (p.host.clone(), p.port);
        self.tried.push(found.0.clone());
        Some(found)
    }

    /// `host` was found not answering: what to do about this page.
    pub fn not_answering(&mut self, host: &str) -> Outcome {
        let waits_on_it = self.pending.iter().any(|p| p.host == host);
        if !self.held_up() || !waits_on_it || self.again.1.iter().any(|h| h == host) {
            return Outcome::Nothing;
        }
        if self.form {
            return Outcome::Offer;
        }
        self.again.1.push(host.to_string());
        Outcome::Reload
    }

    /// When to look again: the moment the next thing here falls due, if any.
    pub fn next_look(&self, now: Instant) -> Option<Duration> {
        if !self.held_up() {
            return None;
        }
        self.pending
            .iter()
            .filter(|p| p.host != self.page_host)
            .flat_map(|p| {
                let age = now.saturating_duration_since(p.since);
                [SAY_AFTER, PROBE_AFTER].into_iter().filter(move |d| *d > age).map(move |d| d - age)
            })
            .min()
    }
}

/// The hosts found not answering, each until it is tried again.
#[derive(Debug, Default)]
pub struct Silent {
    hosts: Vec<(String, Instant)>,
}

impl Silent {
    /// `host` is not answering, from `now`. True if it was not on the list.
    pub fn add(&mut self, host: &str, now: Instant) -> bool {
        let new = !self.hosts.iter().any(|(h, _)| h == host);
        self.hosts.retain(|(h, _)| h != host);
        self.hosts.push((host.to_string(), now));
        new
    }

    /// Those whose time is up leave the list. True if any did.
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.hosts.len();
        self.hosts.retain(|(_, since)| now.saturating_duration_since(*since) < SILENT_FOR);
        self.hosts.len() != before
    }

    /// The list, for the extension's policy.
    pub fn list(&self) -> Vec<String> {
        self.hosts.iter().map(|(h, _)| h.clone()).collect()
    }

    /// When the first of them is due to leave.
    pub fn next_expiry(&self, now: Instant) -> Option<Duration> {
        self.hosts.iter().map(|(_, since)| SILENT_FOR.saturating_sub(now.saturating_duration_since(*since))).min()
    }
}

/// Lab only: hosts taken as not answering without being tried
/// (VERGENCE_WEB_SILENT_HOSTS, commas between them), for a test on a network
/// where every host answers.
fn named_silent(host: &str) -> bool {
    std::env::var("VERGENCE_WEB_SILENT_HOSTS").is_ok_and(|v| v.split(',').any(|h| h.trim().eq_ignore_ascii_case(host)))
}

/// Tries `host` at `port`: true if it answers within `within`. Answering
/// is a connection taken, or refused or found unreachable at once: WebKit
/// hears those too and does not wait. Only a try that gets no word back is
/// a host not answering. A name that cannot be found is WebKit's to say.
/// Waits: call it on a thread of its own.
pub fn probe(host: &str, port: u16, within: Duration) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    if named_silent(host) {
        return false;
    }
    let end = Instant::now() + within;
    let Ok(addrs) = (host, port).to_socket_addrs() else { return true };
    let mut silent = false;
    for addr in addrs {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&addr, left) {
            Ok(_) => return true,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {
                silent = true
            }
            // Refused, unreachable, no route: an answer, of a kind.
            Err(_) => return true,
        }
    }
    !silent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_s_host_and_port() {
        assert_eq!(host_port("https://CDN.Example.com/a.js"), Some(("cdn.example.com".into(), 443)));
        assert_eq!(host_port("http://example.com:8080/x?y#z"), Some(("example.com".into(), 8080)));
        assert_eq!(host_port("https://user:pw@example.com./"), Some(("example.com".into(), 443)));
        assert_eq!(host_port("https://[2001:db8::1]:8443/"), Some(("2001:db8::1".into(), 8443)));
        assert_eq!(host_port("wss://live.example.com"), Some(("live.example.com".into(), 443)));
        for none in [
            "data:text/plain,hi",
            "about:blank",
            "blob:https://example.com/1",
            "file:///a",
            "https:///x",
            "https://example.com:port/",
        ] {
            assert_eq!(host_port(none), None, "{none}");
        }
    }

    #[test]
    fn a_page_held_up_by_a_host_is_said_then_tried_then_loaded_again_once() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut w = Waits::default();
        w.load_started("https://store.example.com/us/en", false);
        w.began(1, "https://store.example.com/us/en", at(0));
        w.began(2, "https://cdn.consent.example/a.js", at(0));
        w.began(3, "https://fonts.example.net/f.woff2", at(1));
        w.ended(1);
        assert_eq!(w.waiting_for(at(2)), None, "not yet");
        assert_eq!(w.next_look(at(2)), Some(Duration::from_secs(1)));
        assert_eq!(w.waiting_for(at(3)), Some("cdn.consent.example"), "the one waited for longest");
        assert_eq!(w.to_probe(at(4)), None);
        w.ended(3);
        assert_eq!(w.to_probe(at(5)), Some(("cdn.consent.example".into(), 443)));
        assert_eq!(w.to_probe(at(6)), None, "tried once in a load");
        assert_eq!(w.not_answering("cdn.consent.example"), Outcome::Reload);
        // Loaded again: the same page. Should the host hold it up once more
        // (the extension's list not yet there), it is not loaded a third time.
        w.load_started("https://store.example.com/us/en", false);
        w.began(4, "https://cdn.consent.example/a.js", at(7));
        assert_eq!(w.to_probe(at(13)), Some(("cdn.consent.example".into(), 443)));
        assert_eq!(w.not_answering("cdn.consent.example"), Outcome::Nothing);
        // Another page: its own count.
        w.load_started("https://store.example.com/other", false);
        w.began(5, "https://cdn.consent.example/a.js", at(20));
        assert_eq!(w.not_answering("cdn.consent.example"), Outcome::Reload);
    }

    #[test]
    fn a_page_that_can_be_read_is_left_alone() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut w = Waits::default();
        w.load_started("https://news.example.com/", false);
        w.began(1, "https://tracker.example.net/pixel", at(0));
        w.parsed();
        assert_eq!(w.waiting_for(at(30)), None, "parsed: what it still loads holds nothing up");
        assert_eq!(w.to_probe(at(30)), None);
        assert_eq!(w.not_answering("tracker.example.net"), Outcome::Nothing);
        assert_eq!(w.next_look(at(1)), None);
        // Its own host slow: the ordinary wait.
        let mut w = Waits::default();
        w.load_started("https://slow.example.com/", false);
        w.began(1, "https://slow.example.com/", at(0));
        w.began(2, "https://slow.example.com/app.js", at(0));
        assert_eq!(w.waiting_for(at(30)), None);
        assert_eq!(w.to_probe(at(30)), None);
        // Ended, or not waited on: nothing to do about a host found silent.
        let mut w = Waits::default();
        w.load_started("https://a.example.com/", false);
        w.began(1, "https://b.example.com/x.js", at(0));
        assert_eq!(w.not_answering("c.example.com"), Outcome::Nothing);
        w.load_ended();
        assert_eq!(w.not_answering("b.example.com"), Outcome::Nothing);
    }

    #[test]
    fn a_form_sent_is_not_sent_again_by_itself() {
        let t0 = Instant::now();
        let mut w = Waits::default();
        w.load_started("https://shop.example.com/pay", true);
        w.began(1, "https://cdn.consent.example/a.js", t0);
        assert_eq!(w.not_answering("cdn.consent.example"), Outcome::Offer);
        assert_eq!(w.not_answering("cdn.consent.example"), Outcome::Offer, "offered, as long as it waits");
    }

    #[test]
    fn a_silent_host_is_refused_for_a_while_then_tried_again() {
        let t0 = Instant::now();
        let mut s = Silent::default();
        assert!(s.add("cdn.consent.example", t0));
        assert!(!s.add("cdn.consent.example", t0 + Duration::from_secs(60)), "known: its time begins again");
        assert_eq!(s.list(), vec!["cdn.consent.example".to_string()]);
        assert!(!s.expire(t0 + Duration::from_secs(600)));
        assert_eq!(s.next_expiry(t0 + Duration::from_secs(600)), Some(Duration::from_secs(60)));
        assert!(s.expire(t0 + Duration::from_secs(660)));
        assert!(s.list().is_empty() && s.next_expiry(t0).is_none());
    }

    #[test]
    fn a_host_that_answers_or_refuses_is_not_silent() {
        use std::net::TcpListener;
        // Listening: answered.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(probe("127.0.0.1", port, Duration::from_secs(2)));
        // Nobody listening: refused at once, which is an answer.
        drop(l);
        assert!(probe("127.0.0.1", port, Duration::from_secs(2)));
        // No such name: WebKit's to say.
        assert!(probe("no-such-host.invalid", 443, Duration::from_secs(2)));
    }
}
