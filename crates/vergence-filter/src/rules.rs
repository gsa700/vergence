//! Protection's network rules matched in the page process (Protection
//! milestone 4, step 2): the blocks the address table cannot hold (a
//! wildcard, a type, a party, sites, a regular expression), and every
//! network exception, judged for each request a page makes instead of by
//! WebKit's content rules, whose matcher slows with every rule it holds.
//!
//! The request's type comes from its own headers, which WebKit has set by
//! the time the page process sees it (Sec-Fetch-Dest and Sec-Fetch-Mode, see
//! [`request_type`]); whether it is a third party's, from Sec-Fetch-Site.
//! A request whose type is not known (a media file's first request, which
//! GStreamer makes without headers) is blocked only by the rules naming no
//! type, and every exception may let it through: a guess never blocks.
//!
//! The page itself (`$document`) is judged here too, by its own load
//! (Sec-Fetch-Dest "document"): on its own site, and undone by no exception
//! but a site let be, as in WebKit. Pop-ups (`$popup`) by the web service,
//! with this same matcher, when a page asks for a new window: their
//! requests are never the page process's to see. What stays in WebKit:
//! WebSocket blocks, regular expressions vergence-regex cannot take, and the
//! exceptions those could need ([`movable`]).
//!
//! Lookups are by token: each rule is filed under one run of letters and
//! digits its pattern must hold whole (the longest; common ones like
//! "https" passed over), and a request looks only at the rules filed under
//! its address's runs. Rules with no such run are filed under the sites
//! they are limited to; the rest are tried for every request. A regular
//! expression is tried only when the address holds its longest required
//! literal. The decision is WebKit's order (crate::compile): an
//! `$important` block wins; otherwise a block counts unless an exception
//! matches, and none does on a site let be.

use std::collections::{HashMap, HashSet};

use crate::parse::{List, Network, Party, Pattern, Types};

/// A request's type from its Sec-Fetch-Dest and Sec-Fetch-Mode headers,
/// as the filters name types; None when not known.
pub fn request_type(dest: &str, mode: &str) -> Option<Types> {
    Some(match dest {
        "document" => Types::DOCUMENT,
        "iframe" | "frame" | "fencedframe" => Types::SUBDOCUMENT,
        "image" => Types::IMAGE,
        "style" => Types::STYLESHEET,
        "script" => Types::SCRIPT,
        "font" => Types::FONT,
        "video" | "audio" | "track" => Types::MEDIA,
        "websocket" => Types::WEBSOCKET,
        // fetch and XMLHttpRequest ask with cors (or same-origin); a beacon
        // and a link's ping with no-cors.
        "empty" if mode == "no-cors" => Types::PING,
        "empty" => Types::XHR,
        "" => return None,
        _ => Types::OTHER,
    })
}

/// Whether a filter can go to this matcher.
///
/// A block that goes here leaves WebKit's rules unless it names WebSocket
/// ([`leaves_webkit`]); an exception stays there too only while a block
/// left there could need it (crate::table).
pub fn movable(n: &Network) -> bool {
    match &n.pattern {
        Pattern::Plain(p) => !p.contains(['\n', '\r']),
        Pattern::Regex(r) => regex(r, n.match_case).is_some(),
    }
}

/// Whether a block this matcher holds can leave WebKit's rules: all but
/// those naming WebSocket, which no request the page process sees is.
pub fn leaves_webkit(n: &Network) -> bool {
    !n.exception && n.types.is_none_or(|t| !t.has(Types::WEBSOCKET))
}

fn regex(re: &str, case: bool) -> Option<vergence_regex::Regex> {
    vergence_regex::Regex::new(re, vergence_regex::Options { ignore_case: !case }).ok()
}

/// A part of a plain pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum El {
    Byte(u8),
    /// `^`: a separator, or the end of the address.
    Sep,
    Star,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Anchor {
    None,
    /// `|`: the address's start.
    Start,
    /// `||`: the start of the host or of a domain in it.
    Host,
}

#[derive(Debug)]
enum Pat {
    /// The pattern's parts, a star added where it is open at either end.
    Plain { anchor: Anchor, els: Vec<El> },
    /// The expression, and a literal the address must hold for it to match.
    Regex(Box<vergence_regex::Regex>, Option<String>),
}

#[derive(Debug)]
struct Rule {
    pat: Pat,
    case: bool,
    types: Option<Types>,
    party: Option<Party>,
    include: Vec<String>,
    exclude: Vec<String>,
}

/// The filter syntax's separator: anything but a letter, a digit, or `_ - . %`.
fn separator(c: u8) -> bool {
    !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'%'))
}

/// A token's characters (an address is cut into tokens at the others).
fn token_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'%'
}

/// Tokens in nearly every address, which narrow nothing.
const COMMON: &[&str] = &["http", "https", "www", "com", "net", "org", "html", "js", "php", "cdn", "static"];

/// Whether `t` matches `p` whole (`*` any run, `^` a separator or the end),
/// the two-pointer way: time at worst the product of the two lengths,
/// however many stars.
fn wild(p: &[El], t: &[u8]) -> bool {
    let (mut pi, mut ti) = (0, 0);
    let mut back: Option<(usize, usize)> = None;
    loop {
        if pi < p.len() {
            match p[pi] {
                El::Star => {
                    back = Some((pi, ti));
                    pi += 1;
                    continue;
                }
                El::Sep if ti == t.len() => {
                    pi += 1;
                    continue;
                }
                El::Sep if separator(t[ti]) => {
                    pi += 1;
                    ti += 1;
                    continue;
                }
                El::Byte(b) if ti < t.len() && t[ti] == b => {
                    pi += 1;
                    ti += 1;
                    continue;
                }
                _ => {}
            }
        } else if ti == t.len() {
            return true;
        }
        match back {
            Some((bp, bt)) if bt < t.len() => {
                back = Some((bp, bt + 1));
                pi = bp + 1;
                ti = bt + 1;
            }
            _ => return false,
        }
    }
}

/// Lowercase unless the rule minds case.
fn fold(s: &str, case: bool) -> String {
    if case { s.to_string() } else { s.to_ascii_lowercase() }
}

/// A plain pattern's anchor, and the rest with whether it is anchored at the end.
fn anchors(p: &str) -> (Anchor, &str, bool) {
    let (anchor, rest) = if let Some(r) = p.strip_prefix("||") {
        (Anchor::Host, r)
    } else if let Some(r) = p.strip_prefix('|') {
        (Anchor::Start, r)
    } else {
        (Anchor::None, p)
    };
    match rest.strip_suffix('|') {
        Some(r) => (anchor, r, true),
        None => (anchor, rest, false),
    }
}

impl Rule {
    fn new(n: &Network) -> Option<Rule> {
        let case = n.match_case;
        let pat = match &n.pattern {
            Pattern::Regex(r) => Pat::Regex(Box::new(regex(r, case)?), literal(r).map(|l| fold(&l, case))),
            Pattern::Plain(p) => {
                let p = fold(p, case);
                let (anchor, rest, end) = anchors(&p);
                let mut els: Vec<El> = Vec::with_capacity(rest.len() + 2);
                if anchor == Anchor::None {
                    els.push(El::Star);
                }
                for b in rest.bytes() {
                    let e = match b {
                        b'*' => El::Star,
                        b'^' => El::Sep,
                        b => El::Byte(b),
                    };
                    if !(e == El::Star && els.last() == Some(&El::Star)) {
                        els.push(e);
                    }
                }
                if !end && els.last() != Some(&El::Star) {
                    els.push(El::Star);
                }
                Pat::Plain { anchor, els }
            }
        };
        Some(Rule {
            pat,
            case,
            types: n.types,
            party: n.party,
            include: n.domains.include.clone(),
            exclude: n.domains.exclude.clone(),
        })
    }

    /// The token a plain pattern is filed under: a run of token characters
    /// it holds whole (nothing but a non-token character or an anchor on
    /// either side), the longest not common one; None if it has none.
    fn token(n: &Network) -> Option<String> {
        let Pattern::Plain(p) = &n.pattern else { return None };
        let p = p.to_ascii_lowercase();
        let (anchor, rest, end) = anchors(&p);
        let b = rest.as_bytes();
        let mut best: Option<&str> = None;
        let mut i = 0;
        while i < b.len() {
            if !token_char(b[i]) {
                i += 1;
                continue;
            }
            let start = i;
            while i < b.len() && token_char(b[i]) {
                i += 1;
            }
            let left = if start == 0 { anchor != Anchor::None } else { b[start - 1] != b'*' };
            let right = if i == b.len() { end } else { b[i] != b'*' };
            let t = &rest[start..i];
            if left && right && t.len() >= 2 && !COMMON.contains(&t) && best.is_none_or(|x| t.len() > x.len()) {
                best = Some(t);
            }
        }
        best.map(str::to_string)
    }

    fn matches(&self, r: &Prepared, exception: bool) -> bool {
        // A filter naming no type is for the default ones (not the page
        // itself, not pop-ups); a request of no known type, only for those
        // naming none, and any exception.
        match r.kind {
            Some(k) if !self.types.unwrap_or(Types::DEFAULT).has(k) => return false,
            None if self.types.is_some() && !exception => return false,
            _ => {}
        }
        match self.party {
            Some(Party::Third) if !r.third => return false,
            Some(Party::First) if r.third => return false,
            _ => {}
        }
        if !self.include.is_empty() && !self.include.iter().any(|d| under(&r.page_host, d)) {
            return false;
        }
        if self.exclude.iter().any(|d| under(&r.page_host, d)) {
            return false;
        }
        let text = if self.case { r.url } else { &r.lower };
        let t = text.as_bytes();
        match &self.pat {
            Pat::Regex(re, lit) => lit.as_ref().is_none_or(|l| text.contains(l.as_str())) && re.is_match(text),
            Pat::Plain { anchor: Anchor::None | Anchor::Start, els } => wild(els, t),
            Pat::Plain { anchor: Anchor::Host, els } => {
                let (h0, h1) = r.host;
                std::iter::once(h0).chain((h0..h1).filter(|&i| t[i] == b'.').map(|i| i + 1)).any(|s| wild(els, &t[s..]))
            }
        }
    }
}

/// The longest run of characters a regular expression must match as they
/// are (at its top level, none of them optional), if 3 or more long; none
/// for one with alternatives.
fn literal(re: &str) -> Option<String> {
    if re.contains('|') {
        return None;
    }
    let b = re.as_bytes();
    let (mut best, mut run) = (String::new(), String::new());
    fn keep(run: &mut String, best: &mut String) {
        if run.len() > best.len() {
            *best = run.clone();
        }
        run.clear();
    }
    let mut i = 0;
    while i < b.len() {
        // The character this step matches as itself, and where the next starts.
        let (lit, next) = match b[i] {
            b'\\' => match b.get(i + 1) {
                Some(&n) if n.is_ascii_punctuation() => (Some(n), i + 2),
                _ => (None, i + 2),
            },
            b'[' => {
                let mut j = i + 1;
                while j < b.len() && b[j] != b']' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                (None, j + 1)
            }
            b'(' => {
                let mut depth = 0;
                let mut j = i;
                while j < b.len() {
                    match b[j] {
                        b'\\' => j += 1,
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                (None, j + 1)
            }
            b'.' | b'^' | b'$' | b'*' | b'+' | b'?' | b'{' | b'}' | b')' | b']' => (None, i + 1),
            c if c.is_ascii() => (Some(c), i + 1),
            _ => (None, i + 1),
        };
        // A quantifier after it makes it optional (`+`: there, but the run ends).
        match (lit, b.get(next)) {
            (Some(_), Some(b'*' | b'?' | b'{')) | (None, _) => keep(&mut run, &mut best),
            (Some(l), Some(b'+')) => {
                run.push(l as char);
                keep(&mut run, &mut best);
            }
            (Some(l), _) => run.push(l as char),
        }
        i = next;
    }
    keep(&mut run, &mut best);
    (best.len() >= 3).then_some(best)
}

/// Whether `a` is `b` or a host under it.
fn under(a: &str, b: &str) -> bool {
    a == b || (a.len() > b.len() && a.ends_with(b) && a.as_bytes()[a.len() - b.len() - 1] == b'.')
}

fn domains(host: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(host), |d| d.find('.').map(|i| &d[i + 1..]))
}

/// Rules filed for lookup.
#[derive(Debug, Default)]
struct Index {
    rules: Vec<Rule>,
    by_token: HashMap<String, Vec<u32>>,
    by_site: HashMap<String, Vec<u32>>,
    rest: Vec<u32>,
}

impl Index {
    fn add(&mut self, n: &Network) {
        let Some(rule) = Rule::new(n) else { return };
        let i = self.rules.len() as u32;
        match Rule::token(n) {
            Some(t) => self.by_token.entry(t).or_default().push(i),
            None if !rule.include.is_empty() => {
                for d in &rule.include {
                    self.by_site.entry(d.clone()).or_default().push(i);
                }
            }
            None => self.rest.push(i),
        }
        self.rules.push(rule);
    }

    fn any(&self, r: &Prepared, exception: bool) -> bool {
        let check = |ids: &[u32]| ids.iter().any(|&i| self.rules[i as usize].matches(r, exception));
        r.tokens.iter().any(|&(a, b)| self.by_token.get(&r.lower[a..b]).is_some_and(|ids| check(ids)))
            || domains(&r.page_host).any(|d| self.by_site.get(d).is_some_and(|ids| check(ids)))
            || check(&self.rest)
    }
}

/// A request, as the page process knows it.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub url: &'a str,
    /// The page's address (the top page's).
    pub page: &'a str,
    /// From [`request_type`]; None when not known.
    pub kind: Option<Types>,
    /// From Sec-Fetch-Site ("cross-site": true); None when not told, then
    /// judged roughly by the two hosts.
    pub third_party: Option<bool>,
}

/// A request made ready for matching.
struct Prepared<'a> {
    url: &'a str,
    lower: String,
    /// The host's place in the address.
    host: (usize, usize),
    page_host: String,
    kind: Option<Types>,
    third: bool,
    /// The address's tokens, each once (places in `lower`).
    tokens: Vec<(usize, usize)>,
}

/// Where an address's host is in it.
fn host_range(url: &str) -> Option<(usize, usize)> {
    let start = url.find("://")? + 3;
    let after = &url[start..];
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let auth = &after[..end];
    let at = auth.rfind('@').map_or(0, |i| i + 1);
    let host_end = if auth[at..].starts_with('[') {
        auth[at..].find(']').map_or(end, |i| at + i + 1)
    } else {
        auth[at..].find(':').map_or(end, |i| at + i)
    };
    Some((start + at, start + host_end))
}

/// A site, roughly (the last two labels; three under a short second-level
/// one like co.uk): only when the request did not say.
fn rough_site(host: &str) -> &str {
    let dots: Vec<usize> = host.match_indices('.').map(|(i, _)| i).collect();
    let n = dots.len();
    if n < 2 {
        return host;
    }
    let second = &host[dots[n - 2] + 1..dots[n - 1]];
    let last = &host[dots[n - 1] + 1..];
    if n >= 3 && last.len() == 2 && second.len() <= 3 {
        return &host[dots[n - 3] + 1..];
    }
    &host[dots[n - 2] + 1..]
}

/// The rules, ready to judge requests.
#[derive(Debug, Default)]
pub struct Matcher {
    blocks: Index,
    important: Index,
    exceptions: Index,
}

impl Matcher {
    /// From lists, their `$badfilter`ed filters left out: every filter
    /// [`movable`] says goes here.
    pub fn build(lists: &[&List]) -> Matcher {
        let bad: HashSet<&str> = lists.iter().flat_map(|l| l.badfilters.iter().map(String::as_str)).collect();
        let mut m = Matcher::default();
        for n in lists.iter().flat_map(|l| l.network.iter()) {
            if bad.contains(n.text.as_str()) || !movable(n) {
                continue;
            }
            match (n.exception, n.important) {
                (true, _) => m.exceptions.add(n),
                (false, true) => m.important.add(n),
                (false, false) => m.blocks.add(n),
            }
        }
        m
    }

    /// Blocks held (`$important` ones too), and exceptions.
    pub fn len(&self) -> (usize, usize) {
        (self.blocks.rules.len() + self.important.rules.len(), self.exceptions.rules.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len().0 == 0
    }

    /// Whether a request is blocked; `let_be`: the page's site is let be
    /// (only `$important` blocks count there).
    pub fn blocks(&self, req: &Request, let_be: bool) -> bool {
        if self.is_empty() {
            return false;
        }
        let Some(host) = host_range(req.url) else { return false };
        let lower = req.url.to_ascii_lowercase();
        // A page's own load is judged as on its own site.
        let page = if req.kind == Some(Types::DOCUMENT) { req.url } else { req.page };
        let page_host = host_range(page).map(|(a, b)| page[a..b].to_ascii_lowercase()).unwrap_or_default();
        let third = req.third_party.unwrap_or_else(|| {
            rough_site(lower[host.0..host.1].trim_end_matches('.')) != rough_site(page_host.trim_end_matches('.'))
        });
        let mut tokens: Vec<(usize, usize)> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let b = lower.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if !token_char(b[i]) {
                i += 1;
                continue;
            }
            let s = i;
            while i < b.len() && token_char(b[i]) {
                i += 1;
            }
            if i - s >= 2 && seen.insert(&lower[s..i]) {
                tokens.push((s, i));
            }
        }
        drop(seen);
        let p = Prepared { url: req.url, lower, host, page_host, kind: req.kind, third, tokens };
        if self.important.any(&p, false) {
            return true;
        }
        !let_be && self.blocks.any(&p, false) && !self.exceptions.any(&p, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    const SITE: &str = "https://news.example/today";

    fn matcher(text: &str) -> Matcher {
        let l = parse(text);
        Matcher::build(&[&l])
    }

    fn req<'a>(url: &'a str, kind: Option<Types>) -> Request<'a> {
        Request { url, page: SITE, kind, third_party: None }
    }

    fn blocks(m: &Matcher, url: &str, kind: Types) -> bool {
        m.blocks(&req(url, Some(kind)), false)
    }

    #[test]
    fn the_headers_say_the_type() {
        assert_eq!(request_type("script", "no-cors"), Some(Types::SCRIPT));
        assert_eq!(request_type("iframe", "navigate"), Some(Types::SUBDOCUMENT));
        assert_eq!(request_type("empty", "cors"), Some(Types::XHR));
        assert_eq!(request_type("empty", "same-origin"), Some(Types::XHR));
        assert_eq!(request_type("empty", "no-cors"), Some(Types::PING));
        assert_eq!(request_type("video", "no-cors"), Some(Types::MEDIA));
        assert_eq!(request_type("worker", "same-origin"), Some(Types::OTHER));
        assert_eq!(request_type("", ""), None);
    }

    #[test]
    fn wildcards_separators_and_anchors() {
        let m = matcher("/banner/*/img^\n|https://start.example/x|\n||host.example/ads/\nad_frame\n");
        assert!(blocks(&m, "https://a.example/banner/1/2/img?x", Types::IMAGE));
        assert!(blocks(&m, "https://a.example/banner/1/img", Types::IMAGE), "^ at the end");
        assert!(!blocks(&m, "https://a.example/banner/1/imgs", Types::IMAGE));
        assert!(blocks(&m, "https://start.example/x", Types::SCRIPT));
        assert!(!blocks(&m, "https://start.example/xy", Types::SCRIPT));
        assert!(blocks(&m, "https://cdn.host.example/ads/a.js", Types::SCRIPT), "a domain in the host");
        assert!(!blocks(&m, "https://nothost.example/ads/a.js", Types::SCRIPT));
        assert!(!blocks(&m, "https://a.example/?u=host.example/ads/", Types::SCRIPT), "|| is the host's");
        assert!(blocks(&m, "https://a.example/AD_FRAME.html", Types::SUBDOCUMENT), "case folded");
    }

    #[test]
    fn types_party_and_sites() {
        let m = matcher(
            "||t.example^$script\n/track/*$third-party\n/own/*$1p\n/only/*$domain=news.example|~sports.news.example\n",
        );
        assert!(blocks(&m, "https://t.example/a.js", Types::SCRIPT));
        assert!(!blocks(&m, "https://t.example/a.png", Types::IMAGE));
        assert!(!m.blocks(&req("https://t.example/a.js", None), false), "a typed block never guesses");
        assert!(blocks(&m, "https://other.example/track/x", Types::IMAGE));
        assert!(!blocks(&m, "https://www.news.example/track/x", Types::IMAGE), "the page's own site");
        let first = Request {
            url: "https://cdn.other.example/track/x",
            page: SITE,
            kind: Some(Types::IMAGE),
            third_party: Some(false),
        };
        assert!(!m.blocks(&first, false), "Sec-Fetch-Site said same-site");
        assert!(blocks(&m, "https://img.news.example/own/x", Types::IMAGE));
        assert!(!blocks(&m, "https://other.example/own/x", Types::IMAGE));
        assert!(blocks(&m, "https://x.example/only/a", Types::IMAGE));
        let sports = Request {
            url: "https://x.example/only/a",
            page: "https://sports.news.example/",
            kind: Some(Types::IMAGE),
            third_party: None,
        };
        assert!(!m.blocks(&sports, false));
        let elsewhere = Request {
            url: "https://x.example/only/a",
            page: "https://blog.example/",
            kind: Some(Types::IMAGE),
            third_party: None,
        };
        assert!(!m.blocks(&elsewhere, false));
    }

    #[test]
    fn exceptions_important_and_sites_let_be() {
        let m =
            matcher("/ads/*\n@@/ads/ok/*$image\n@@/ads/any/*$script\n||imp.example/ads/$important\n@@||imp.example^\n");
        assert!(blocks(&m, "https://x.example/ads/a.png", Types::IMAGE));
        assert!(!blocks(&m, "https://x.example/ads/ok/a.png", Types::IMAGE));
        assert!(blocks(&m, "https://x.example/ads/ok/a.js", Types::SCRIPT), "the exception is for images");
        assert!(
            !m.blocks(&req("https://x.example/ads/any/a.webm", None), false),
            "an exception may let a guess through"
        );
        assert!(blocks(&m, "https://imp.example/ads/a", Types::IMAGE), "$important wins");
        assert!(!m.blocks(&req("https://x.example/ads/a.png", Some(Types::IMAGE)), true), "let be");
        assert!(m.blocks(&req("https://imp.example/ads/a", Some(Types::IMAGE)), true), "but not for $important");
        assert!(!blocks(&m, "https://x.example/ads/", Types::DOCUMENT), "an untyped block is not for the page itself");
    }

    #[test]
    fn the_page_itself_and_pop_ups() {
        let m = matcher(
            "||mal.example^$document\n@@||mal.example^\n||pop.example^$popup\n@@||pop.example/ok$popup\n/ads/*\n",
        );
        let page =
            |url| Request { url, page: "https://elsewhere.example/", kind: Some(Types::DOCUMENT), third_party: None };
        assert!(m.blocks(&page("https://www.mal.example/x"), false), "no exception undoes the page itself");
        assert!(!m.blocks(&page("https://www.mal.example/x"), true), "but a site let be does");
        assert!(!m.blocks(&page("https://x.example/ads/1"), false));
        assert!(!blocks(&m, "https://mal.example/a.js", Types::SCRIPT), "$document is for the page itself only");
        let popup = |url| Request { url, page: SITE, kind: Some(Types::POPUP), third_party: None };
        assert!(m.blocks(&popup("https://pop.example/x"), false));
        assert!(!m.blocks(&popup("https://pop.example/ok"), false), "a $popup exception");
        assert!(!m.blocks(&popup("https://x.example/ads/1"), false), "an untyped block is not for pop-ups");
        assert!(!blocks(&m, "https://pop.example/x.js", Types::SCRIPT));
    }

    #[test]
    fn regular_expressions_with_their_literal() {
        let m =
            matcher("/^https?:\\/\\/[a-z]+\\.example\\/pixel\\d+\\.gif/\n/(?:ad|track)server/\n/Upper/$match-case\n");
        assert!(blocks(&m, "https://abc.example/pixel12.gif", Types::IMAGE));
        assert!(!blocks(&m, "https://abc.example/pixel.gif", Types::IMAGE));
        assert!(blocks(&m, "https://x.example/trackserver/1", Types::XHR));
        assert!(blocks(&m, "https://x.example/Upper", Types::XHR));
        assert!(!blocks(&m, "https://x.example/upper", Types::XHR));
        assert_eq!(literal(r"^https?:\/\/[a-z]+\.example\/pixel\d+\.gif").as_deref(), Some(".example/pixel"));
        assert_eq!(literal("(?:ad|track)server"), None);
        assert_eq!(literal("abd?ef"), None, "d is optional: ab and ef are too short");
        assert_eq!(literal("abc+def"), Some("abc".into()));
    }

    #[test]
    fn tokens_are_whole_runs() {
        let t = |p: &str| Rule::token(&parse(p).network[0]);
        assert_eq!(t("/banner/*/img^").as_deref(), Some("banner"));
        assert_eq!(t("||adserver.example^").as_deref(), Some("adserver"));
        assert_eq!(t("ad_frame"), None, "open at both ends: frame may run on");
        assert_eq!(t("|ad_frame").as_deref(), Some("ad"));
        assert_eq!(t("*banner*"), None);
        assert_eq!(t("https://*"), None, "common");
    }

    /// The filter syntax's match, the slow way (as table::glob), to check `wild`.
    fn reference(p: &[El], t: &[u8]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some((El::Star, rest)) => (0..=t.len()).any(|i| reference(rest, &t[i..])),
            Some((El::Sep, rest)) => match t.split_first() {
                None => reference(rest, t),
                Some((&c, more)) => separator(c) && reference(rest, more),
            },
            Some((El::Byte(b), rest)) => t.first() == Some(b) && reference(rest, &t[1..]),
        }
    }

    #[test]
    fn wild_agrees_with_the_slow_way() {
        let mut seed: u64 = 0x2545F4914F6CDD1D;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let alphabet = *b"ab/.";
        for _ in 0..200_000 {
            let p: Vec<El> = (0..next(7))
                .map(|_| match next(6) {
                    0 => El::Star,
                    1 => El::Sep,
                    _ => El::Byte(alphabet[next(4) as usize]),
                })
                .collect();
            let t: Vec<u8> = (0..next(9)).map(|_| alphabet[next(4) as usize]).collect();
            assert_eq!(wild(&p, &t), reference(&p, &t), "{p:?} {:?}", String::from_utf8_lossy(&t));
        }
    }

    /// The real lists: what moves here, what stays in WebKit, how long the
    /// matcher takes to build and to judge real requests
    /// (VERGENCE_REAL_LISTS=<folder of .txt lists>, VERGENCE_REAL_REQUESTS=<file
    /// of url, page, dest, mode, site lines, tab-separated>).
    #[test]
    #[ignore]
    fn real_lists() {
        let Ok(dir) = std::env::var("VERGENCE_REAL_LISTS") else { return };
        let mut lists = Vec::new();
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "txt") {
                lists.push(parse(&std::fs::read_to_string(e.path()).unwrap()));
            }
        }
        let refs: Vec<&List> = lists.iter().collect();
        let table = crate::table::Table::build(&refs);
        let bytes = table.to_bytes();
        let view = crate::table::View::new(&bytes).unwrap();
        let started = std::time::Instant::now();
        let again = parse(view.rules_text());
        let m = Matcher::build(&[&again]);
        let built = started.elapsed();
        let before = crate::compile_except(&refs, crate::compile::MAX_RULES, &Default::default(), true);
        let old_taken: HashSet<String> = {
            let mut t = table.taken.clone();
            t.retain(|x| !table.rules.contains(x));
            t
        };
        let step1 = crate::compile_except(&refs, crate::compile::MAX_RULES, &old_taken, true);
        let after = crate::compile_narrowed(&refs, crate::compile::MAX_RULES, &table.taken, &table.narrowed, true);
        println!(
            "lists {}; addresses {}; rules lines {} (parsed again: {} network)",
            lists.len(),
            table.addresses.len(),
            table.rules.len(),
            again.network.len()
        );
        println!("matcher (blocks, exceptions) {:?}, built in {:?}", m.len(), built);
        println!(
            "WebKit rules: none moved {}; table only (step 1) {}; table + rules {}",
            before.rules, step1.rules, after.rules
        );
        {
            let all: String = after.filters.join("\n");
            let rules: Vec<&str> = all.split("{\"trigger\"").skip(1).collect();
            let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
            for r in &rules {
                let action = if r.contains("ignore-previous-rules") {
                    "ignore"
                } else if r.contains("css-display-none") {
                    "hide"
                } else if r.contains("\"block\"") {
                    "block"
                } else {
                    "other"
                };
                let ty = if r.contains("top-frame") {
                    "top-frame"
                } else if r.contains("popup") {
                    "popup"
                } else if r.contains("websocket") {
                    "websocket"
                } else if r.contains("resource-type") {
                    "typed"
                } else {
                    "any"
                };
                let site = if r.contains("if-domain") {
                    "+sites"
                } else if r.contains("unless-domain") {
                    "-sites"
                } else {
                    ""
                };
                *kinds.entry(format!("{action} {ty}{site}")).or_default() += 1;
            }
            println!("WebKit rules left by kind ({} in {} filters): {kinds:#?}", rules.len(), after.filters.len());
        }
        let bad: HashSet<&str> = refs.iter().flat_map(|l| l.badfilters.iter().map(String::as_str)).collect();
        let left: Vec<&Network> = refs
            .iter()
            .flat_map(|l| l.network.iter())
            .filter(|n| !n.exception && !table.taken.contains(&n.text) && !bad.contains(n.text.as_str()))
            .collect();
        let mut why: std::collections::BTreeMap<&str, usize> = Default::default();
        for n in &left {
            let k = match (&n.pattern, n.types) {
                (Pattern::Regex(_), _) if !movable(n) => "regex vergence-regex refuses",
                (_, Some(t)) if t.has(Types::DOCUMENT) => "the page itself",
                (_, Some(t)) if t.has(Types::POPUP) => "pop-up",
                (_, Some(t)) if t.has(Types::WEBSOCKET) => "websocket",
                _ => "other (duplicate, badfilter or unreadable line)",
            };
            *why.entry(k).or_default() += 1;
        }
        println!("blocks left in WebKit {}: {why:?}", left.len());
        for n in left.iter().filter(|n| n.types.is_none_or(|t| !t.has(Types::WEBSOCKET))).take(30) {
            println!("  left: {:?} types {:?} movable {}", n.text, n.types, movable(n));
        }
        let Ok(reqs) = std::env::var("VERGENCE_REAL_REQUESTS") else { return };
        let text = std::fs::read_to_string(reqs).unwrap();
        let rows: Vec<Vec<&str>> =
            text.lines().map(|l| l.split('\t').collect()).filter(|f: &Vec<&str>| f.len() == 5).collect();
        let started = std::time::Instant::now();
        let mut blocked = Vec::new();
        for _ in 0..10 {
            blocked.clear();
            for f in &rows {
                let third = match f[4] {
                    "cross-site" => Some(true),
                    "same-origin" | "same-site" => Some(false),
                    _ => None,
                };
                let r = Request { url: f[0], page: f[1], kind: request_type(f[2], f[3]), third_party: third };
                if m.blocks(&r, view.let_be(f[1])) || view.blocks(f[0], f[1]) {
                    blocked.push(f[0]);
                }
            }
        }
        let each = started.elapsed() / (10 * rows.len().max(1) as u32);
        println!("requests {}, blocked {}, {:?} a request (table + rules)", rows.len(), blocked.len(), each);
        for b in blocked.iter().take(25) {
            println!("  blocked {}", &b[..b.len().min(110)]);
        }
    }
}
