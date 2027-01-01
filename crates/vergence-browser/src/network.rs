// A page opened before the network is there (the tabs given back at a login
// that is quicker than the Wi-Fi) fails at once, and would show its error
// until the person reloads it. It is loaded again by itself when the network
// is another than the one it failed on: an address come, or the name servers.
// A page that fails on a network that stays as it is keeps its error.

use std::time::{Duration, Instant};

use vergence_net::ifaces;

/// How often the network is looked at while a page waits for it.
pub const LOOK: Duration = Duration::from_secs(1);
/// How long after it failed a page is still loaded by itself.
const WAITS: Duration = Duration::from_secs(300);

/// What of the network decides whether a page can come.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Network {
    /// The addresses that reach past this computer.
    addrs: Vec<String>,
    /// The name servers' file.
    names: Vec<u8>,
}

/// The network now.
pub fn now() -> Network {
    let mut addrs: Vec<String> = ifaces::list()
        .unwrap_or_default()
        .into_iter()
        .filter(|f| f.up && f.carrier && f.kind != ifaces::Kind::Loopback)
        .flat_map(|f| f.addrs)
        .filter(|(a, _)| match a {
            std::net::IpAddr::V4(a) => !a.is_link_local() && !a.is_loopback(),
            std::net::IpAddr::V6(a) => !a.is_unicast_link_local() && !a.is_loopback(),
        })
        .map(|(a, _)| a.to_string())
        .collect();
    addrs.sort();
    // VERGENCE_TEST_RESOLV: another file in its place, for the display suite.
    let file = std::env::var_os("VERGENCE_TEST_RESOLV").unwrap_or_else(|| "/etc/resolv.conf".into());
    Network { addrs, names: std::fs::read(file).unwrap_or_default() }
}

/// The address a tab was opened for, until its page has come.
pub struct Waiting {
    uri: String,
    /// The network when it was last asked for.
    asked_on: Network,
    /// Its load was seen under way: what the view said before is of the last one.
    under_way: bool,
    failed: bool,
    /// When it first failed.
    since: Option<Instant>,
}

impl Waiting {
    pub fn new(uri: &str, on: Network) -> Waiting {
        Waiting { uri: uri.into(), asked_on: on, under_way: false, failed: false, since: None }
    }

    /// Whether `uri` is the page waited for (an engine ends a bare host in a slash).
    pub fn is_for(&self, uri: &str) -> bool {
        self.uri.trim_end_matches('/') == uri.trim_end_matches('/')
    }

    /// A page failed to load.
    pub fn failed(&mut self, uri: &str) {
        if self.is_for(uri) {
            self.failed = true;
            self.since.get_or_insert_with(Instant::now);
        }
    }

    pub fn has_failed(&self) -> bool {
        self.failed
    }

    /// Whether it has come, by how far the view's load is.
    pub fn has_come(&mut self, fraction: f64, loading: bool) -> bool {
        self.under_way |= loading;
        self.under_way && !self.failed && !loading && fraction >= 1.0
    }

    /// It waited long enough: its error stays.
    pub fn is_over(&self) -> bool {
        self.since.is_some_and(|at| at.elapsed() >= WAITS)
    }

    /// Whether to load it again, the network being `now`; then it is asked for on that one.
    pub fn again(&mut self, now: &Network) -> bool {
        let again = self.failed && !now.addrs.is_empty() && *now != self.asked_on;
        if again {
            self.asked_on = now.clone();
            (self.failed, self.under_way) = (false, false);
        }
        again
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(addrs: &[&str], names: &str) -> Network {
        Network { addrs: addrs.iter().map(|a| a.to_string()).collect(), names: names.into() }
    }

    #[test]
    fn loaded_again_as_the_network_comes() {
        let mut w = Waiting::new("https://example.org", net(&[], ""));
        assert!(!w.again(&net(&["192.0.2.7"], "")), "it has not failed");
        w.failed("https://example.org/");
        assert!(!w.again(&net(&[], "x")), "still no address");
        // The address first, then the name servers: the first try may fail.
        assert!(w.again(&net(&["192.0.2.7"], "")));
        w.failed("https://example.org/");
        assert!(!w.again(&net(&["192.0.2.7"], "")), "once on each network");
        assert!(w.again(&net(&["192.0.2.7"], "nameserver 192.0.2.1")));
        assert!(!w.has_come(1.0, false), "that was the load that failed");
        assert!(!w.has_come(0.4, true));
        assert!(w.has_come(1.0, false));
        assert!(!w.again(&net(&["192.0.2.8"], "")), "a page that came is left alone");
    }

    #[test]
    fn a_page_that_is_gone_keeps_its_error() {
        let here = net(&["192.0.2.7"], "nameserver 192.0.2.1");
        let mut w = Waiting::new("https://gone.example/", here.clone());
        w.failed("https://gone.example/");
        assert!(!w.again(&here));
        let mut other = Waiting::new("https://example.org/", net(&[], ""));
        other.failed("https://elsewhere.example/");
        assert!(!other.again(&here), "another page's failure is not its own");
    }
}
