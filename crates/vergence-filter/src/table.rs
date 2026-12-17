//! Protection's address table: blocks that name only an address (a host,
//! or a host and a path), matched by lookup instead of by WebKit's content
//! rules.
//!
//! WebKit's content-rule matcher gets slower with every rule it holds, and
//! the lists are mostly such addresses: URLhaus alone is over 200,000 full
//! addresses of malware, EasyList and EasyPrivacy some 90,000 hosts. Held as
//! content rules they cost seconds of a busy page's time. Here they are a
//! sorted file, looked up by the request's host and each domain above it:
//! the same few steps whether the table holds a hundred or a million.
//!
//! [`Table::build`] takes from the lists the blocks that fit (a `||host^`
//! or `||host/path` pattern, no wildcard, no option but `$all`). The
//! exceptions that could undo them come too:
//!
//! - an exception naming a host (`@@||cdn.example/lib.js$domain=a.example`)
//!   is in the table with its pattern after the host, its sites and whether
//!   it is for the host's own pages (`$1p`), and a block it matches is not
//!   made. Its types are not (a request's type is not known where the table
//!   is used): such an exception lets a little more through than WebKit
//!   would, never less;
//! - a page-wide exception (`$document`), and an exception naming no host
//!   but naming sites (`@@/banner/ad/*$domain=shop.example`): on those
//!   sites' pages the table blocks nothing (they are "let be");
//! - an exception naming neither a host nor sites (a few dozen in the usual
//!   lists, such as `@@/wp-content/plugins/some-counter/*`) cannot undo an
//!   address in the table: a deliberate difference, the addresses being ad,
//!   tracker and malware hosts and the exceptions for other sites.
//!
//! Every exception also stays in WebKit's rules, for the blocks that stay
//! there. [`View::blocks`] is the lookup, for the web process: a pure
//! function of the table's bytes and the two addresses.

use std::collections::{BTreeSet, HashSet};

use crate::parse::{List, Network, PageKind, Party, Pattern, Types};

/// The first line of a table file, then the let-be sites', the
/// exceptions' and the rules' counts.
const MAGIC: &str = "vergence-table 3";

/// An address blocked.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Address {
    /// Lowercase, without a port: the host or a domain above it.
    pub host: String,
    /// Empty (the whole host), or from its first `/`, lowercase.
    pub path: String,
    /// After the path, a separator or the end (`^`); else anything.
    pub separator: bool,
    /// The page itself is blocked too (`$all`), not only what pages load.
    pub page: bool,
}

/// An exception naming a host, as the table keeps it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Exception {
    pub host: String,
    /// The pattern after the host (`/lib.js`, `^`, empty), lowercase.
    pub rest: String,
    /// Only on pages of the host's own site (`$1p`).
    pub own_site: bool,
    /// Only on these sites' pages (none: on any).
    pub sites: Vec<String>,
}

/// The addresses taken out of the lists, and what can undo them.
#[derive(Debug, Default)]
pub struct Table {
    pub addresses: Vec<Address>,
    pub exceptions: Vec<Exception>,
    /// Sites on whose pages the table blocks nothing.
    pub let_be: BTreeSet<String>,
    /// The filter texts taken: [`crate::compile_except`] leaves them out.
    pub taken: HashSet<String>,
    /// The filters for [`crate::rules`] (Protection milestone 4, step 2),
    /// by their texts: the blocks that are not addresses (taken too, but
    /// for WebSocket ones) and every exception (taken unless a block left
    /// in WebKit could need it).
    pub rules: Vec<String>,
    /// Filters in [`Table::rules`] kept in WebKit for WebSocket requests
    /// alone ([`crate::compile_narrowed`]): blocks that also name WebSocket,
    /// and exceptions only WebSocket blocks left there could need.
    pub narrowed: HashSet<String>,
}

/// A host's own characters, as the lists write them.
fn host_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-' || c == '_'
}

/// A path's characters that mean only themselves in a pattern.
fn path_char(c: char) -> bool {
    c.is_ascii_graphic() && !matches!(c, '*' | '^' | '|' | '$')
}

/// A field's characters: none of the file's own separators.
fn plain_field(s: &str) -> bool {
    !s.contains(['\t', '\n', ','])
}

/// A block's address, if it is one (see the module's words).
fn address(n: &Network) -> Option<Address> {
    if n.exception || n.important || n.match_case || n.party.is_some() || !n.domains.is_empty() {
        return None;
    }
    let page = match n.types {
        None => false,
        Some(t) if t == Types::ALL => true,
        Some(_) => return None,
    };
    let Pattern::Plain(p) = &n.pattern else { return None };
    let rest = p.strip_prefix("||")?;
    let (rest, separator) = match rest.strip_suffix('^') {
        Some(r) => (r, true),
        None => (rest, false),
    };
    let (host, path) = match rest.find('/') {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    // A host alone must end at a separator (`||ads.example` would be a
    // prefix of `ads.example.net` too).
    if host.is_empty() || !host.chars().all(host_char) || host.starts_with('.') || host.ends_with('.') {
        return None;
    }
    if (path.is_empty() && !separator) || !path.chars().all(path_char) {
        return None;
    }
    Some(Address { host: host.to_string(), path: path.to_ascii_lowercase(), separator, page })
}

/// The host an exception names and its pattern after the host
/// (`@@||cdn.example/x^` → cdn.example, `/x^`).
fn exception_host(n: &Network) -> Option<(String, String)> {
    let Pattern::Plain(p) = &n.pattern else { return None };
    let rest = p.strip_prefix("||")?;
    let host: String = rest.chars().take_while(|c| host_char(*c)).collect();
    let after = &rest[host.len()..];
    // A host running into a wildcard (`@@||www.*.example^`) is no host.
    if after.starts_with('*') || !plain_field(after) {
        return None;
    }
    let host = host.trim_end_matches('.').to_string();
    host.contains('.').then(|| (host, after.to_ascii_lowercase()))
}

/// A host and each domain above it.
fn domains(host: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(host), |d| d.find('.').map(|i| &d[i + 1..]))
}

/// Whether `a` is `b` or a host under it.
fn under(a: &str, b: &str) -> bool {
    a == b || (a.len() > b.len() && a.ends_with(b) && a.as_bytes()[a.len() - b.len() - 1] == b'.')
}

/// The filter syntax's separator: anything but a letter, a digit, or `_ - . %`.
fn separator(c: u8) -> bool {
    !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'%'))
}

/// Whether a pattern (`/*/contributors`, `^`) matches the start of `t`, as
/// the filter syntax matches: `*` any run, `^` a separator or the end,
/// anything after the pattern allowed unless it ends with `|`.
fn glob(p: &[u8], t: &[u8]) -> bool {
    match p.split_first() {
        None => true,
        Some((b'|', [])) => t.is_empty(),
        Some((b'*', rest)) => (0..=t.len()).any(|i| glob(rest, &t[i..])),
        Some((b'^', rest)) => match t.split_first() {
            None => glob(rest, t),
            Some((&c, more)) => separator(c) && glob(rest, more),
        },
        Some((&c, rest)) => t.first() == Some(&c) && glob(rest, &t[1..]),
    }
}

impl Table {
    /// The addresses in `lists` (less `$badfilter`ed ones), the exceptions
    /// that could undo them, and the sites let be.
    pub fn build(lists: &[&List]) -> Table {
        let bad: HashSet<&str> = lists.iter().flat_map(|l| l.badfilters.iter().map(String::as_str)).collect();
        let networks = || lists.iter().flat_map(|l| l.network.iter()).filter(|n| !bad.contains(n.text.as_str()));
        let mut t = Table::default();
        let mut exceptions: BTreeSet<Exception> = BTreeSet::new();
        for n in networks().filter(|n| n.exception) {
            let sites: Vec<String> = n.domains.include.iter().filter(|s| plain_field(s)).cloned().collect();
            match exception_host(n) {
                Some((host, rest)) => {
                    exceptions.insert(Exception { host, rest, own_site: n.party == Some(Party::First), sites });
                }
                None => t.let_be.extend(sites),
            }
        }
        t.exceptions = exceptions.into_iter().collect();
        for p in lists.iter().flat_map(|l| l.page.iter()) {
            if p.kind == PageKind::Document && plain_field(&p.host) {
                t.let_be.insert(p.host.clone());
            }
        }
        let mut seen: HashSet<Address> = HashSet::new();
        for n in networks().filter(|n| !n.exception) {
            let Some(a) = address(n) else { continue };
            t.taken.insert(n.text.clone());
            if seen.insert(a.clone()) {
                t.addresses.push(a);
            }
        }
        t.addresses.sort();
        let mut kept: HashSet<&str> = HashSet::new();
        for n in networks() {
            let text = n.text.as_str();
            // A line the parser would read as something else stays in WebKit.
            let plain_line = !text.contains(['\n', '\r']) && !text.starts_with(['!', '[', '#']);
            if t.taken.contains(text) || !plain_line || !crate::rules::movable(n) || !kept.insert(text) {
                continue;
            }
            if crate::rules::leaves_webkit(n) {
                t.taken.insert(n.text.clone());
            } else if !n.exception {
                t.narrowed.insert(n.text.clone());
            }
            t.rules.push(n.text.clone());
        }
        // The exceptions WebKit keeps: those for a type some block left there
        // (one WebKit can take) is for; the others would undo nothing there.
        let carried = |n: &Network| match &n.pattern {
            Pattern::Plain(p) => crate::pattern::plain(p).is_ok(),
            Pattern::Regex(r) => crate::pattern::regex(r).is_ok(),
        };
        let left: Types =
            networks().filter(|n| !n.exception && !t.taken.contains(&n.text) && carried(n)).fold(Types(0), |all, n| {
                all.with(if t.narrowed.contains(&n.text) {
                    Types::WEBSOCKET
                } else {
                    n.types.unwrap_or(Types::DEFAULT)
                })
            });
        for n in networks().filter(|n| n.exception && kept.contains(n.text.as_str())) {
            let types = n.types.unwrap_or(Types::DEFAULT);
            if types.0 & left.0 == 0 {
                t.taken.insert(n.text.clone());
            } else if types.0 & left.0 == Types::WEBSOCKET.0 && types != Types::WEBSOCKET {
                // Needed there for WebSocket blocks alone: kept to those.
                t.narrowed.insert(n.text.clone());
            }
        }
        t
    }

    /// The table's file: the magic and the counts; the let-be sites; the
    /// exceptions (host, flag, pattern, sites); the rules (a filter a line,
    /// as the lists write them); the addresses (host, flags, path); fields
    /// tab-separated, exceptions and addresses sorted by host.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = format!("{MAGIC} {} {} {}\n", self.let_be.len(), self.exceptions.len(), self.rules.len());
        for s in &self.let_be {
            out.push_str(s);
            out.push('\n');
        }
        for e in &self.exceptions {
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                e.host,
                if e.own_site { '1' } else { '-' },
                e.rest,
                e.sites.join(",")
            ));
        }
        for r in &self.rules {
            out.push_str(r);
            out.push('\n');
        }
        for a in &self.addresses {
            let flags = [if a.page { 'a' } else { 's' }, if a.separator { '^' } else { '*' }];
            out.push_str(&format!("{}\t{}{}\t{}\n", a.host, flags[0], flags[1], a.path));
        }
        out.into_bytes()
    }
}

/// A table file, read for lookups: its parts found once.
pub struct View<'a> {
    t: &'a [u8],
    let_be: Vec<&'a str>,
    /// The exceptions' lines, the rules', and the addresses' (each a byte range of `t`).
    exceptions: (usize, usize),
    rules: (usize, usize),
    addresses: (usize, usize),
}

/// The end of the line starting at `at` (its newline, or the end).
fn line_end(t: &[u8], at: usize) -> usize {
    t[at..].iter().position(|&b| b == b'\n').map_or(t.len(), |p| at + p)
}

impl<'a> View<'a> {
    /// None for bytes that are not a whole table.
    pub fn new(t: &'a [u8]) -> Option<View<'a>> {
        let first_end = line_end(t, 0);
        let first = std::str::from_utf8(&t[..first_end]).ok()?;
        let mut counts = first.strip_prefix(MAGIC)?.split_whitespace().map(|c| c.parse::<usize>().ok());
        let (sites, exceptions, rules) = (counts.next()??, counts.next()??, counts.next()??);
        let mut at = (first_end + 1).min(t.len());
        let mut let_be = Vec::with_capacity(sites);
        for _ in 0..sites {
            let end = line_end(t, at);
            if end == t.len() {
                return None;
            }
            let_be.push(std::str::from_utf8(&t[at..end]).ok()?);
            at = end + 1;
        }
        let mut skip = |n: usize| {
            let from = at;
            for _ in 0..n {
                let end = line_end(t, at);
                if end == t.len() {
                    return None;
                }
                at = end + 1;
            }
            Some((from, at))
        };
        let exceptions = skip(exceptions)?;
        let rules = skip(rules)?;
        Some(View { t, let_be, exceptions, rules, addresses: (at, t.len()) })
    }

    /// The rules' lines, for [`crate::rules::Matcher`] (parsed as a list).
    pub fn rules_text(&self) -> &'a str {
        std::str::from_utf8(&self.t[self.rules.0..self.rules.1]).unwrap_or("")
    }

    /// The sites let be.
    pub fn let_be_sites(&self) -> Vec<String> {
        self.let_be.iter().map(|s| s.to_string()).collect()
    }

    /// Whether the page at `page` is on a site let be.
    pub fn let_be(&self, page: &str) -> bool {
        let page_host = split_url(page).map(|(h, _)| h).unwrap_or_default();
        self.let_be.iter().any(|s| under(&page_host, s))
    }

    /// The lines in `range` whose first field is `host` (the lines are sorted).
    fn lines(&self, range: (usize, usize), host: &[u8]) -> impl Iterator<Item = &'a [u8]> {
        let t = self.t;
        let field = move |at: usize| {
            let end = t[at..range.1].iter().position(|&b| b == b'\t' || b == b'\n').map_or(range.1, |p| at + p);
            &t[at..end]
        };
        // The first line whose host is not less than `host`, by halving.
        let (mut a, mut b) = range;
        while a < b {
            let mid = a + (b - a) / 2;
            let start = t[a..mid].iter().rposition(|&x| x == b'\n').map_or(a, |p| a + p + 1);
            if field(start) < host {
                a = (line_end(t, start) + 1).min(range.1);
            } else {
                b = start;
            }
        }
        let mut at = a;
        std::iter::from_fn(move || {
            if at >= range.1 || field(at) != host {
                return None;
            }
            let end = line_end(t, at).min(range.1);
            let line = &t[at..end];
            at = end + 1;
            Some(line)
        })
    }

    /// Whether the table blocks a request for `url` from the page at `page`
    /// (the page's own load when the two are the same).
    pub fn blocks(&self, url: &str, page: &str) -> bool {
        let Some((host, rest)) = split_url(url) else { return false };
        let page_host = split_url(page).map(|(h, _)| h).unwrap_or_default();
        if self.let_be.iter().any(|s| under(&page_host, s)) {
            return false;
        }
        let own_page = url == page;
        let rest = rest.to_ascii_lowercase();
        let blocked = domains(&host).any(|d| {
            self.lines(self.addresses, d.as_bytes()).any(|line| {
                let mut f = line.split(|&b| b == b'\t').skip(1);
                let (flags, path) = (f.next().unwrap_or(b""), f.next().unwrap_or(b""));
                let hit = path.is_empty()
                    || (rest.as_bytes().starts_with(path)
                        && (flags.get(1) != Some(&b'^')
                            || rest.as_bytes().get(path.len()).is_none_or(|&c| separator(c))));
                hit && (flags.first() == Some(&b'a') || !own_page)
            })
        });
        blocked && !self.excepted(&host, &rest, &page_host)
    }

    /// Whether an exception in the table lets this request through.
    fn excepted(&self, host: &str, rest: &str, page_host: &str) -> bool {
        domains(host).any(|d| {
            self.lines(self.exceptions, d.as_bytes()).any(|line| {
                let mut f = line.split(|&b| b == b'\t').skip(1);
                let (flag, pattern, sites) =
                    (f.next().unwrap_or(b""), f.next().unwrap_or(b""), f.next().unwrap_or(b""));
                let on_site = sites.is_empty()
                    || sites.split(|&b| b == b',').any(|s| std::str::from_utf8(s).is_ok_and(|s| under(page_host, s)));
                let own = flag != b"1" || under(page_host, d);
                on_site && own && glob(pattern, rest.as_bytes())
            })
        })
    }
}

/// The parts of an address the lookup needs: its host (lowercase, no port
/// or user) and the rest from the path on.
fn split_url(url: &str) -> Option<(String, &str)> {
    let after = &url[url.find("://")? + 3..];
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let authority = &after[..end];
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = if authority.starts_with('[') {
        authority.split(']').next().map(|h| format!("{h}]"))?
    } else {
        authority.split(':').next().unwrap_or(authority).to_string()
    };
    Some((host.to_ascii_lowercase(), &after[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn table(text: &str) -> (Table, Vec<u8>) {
        let l = parse(text);
        let t = Table::build(&[&l]);
        let b = t.to_bytes();
        (t, b)
    }

    fn blocks(b: &[u8], url: &str, page: &str) -> bool {
        View::new(b).is_some_and(|v| v.blocks(url, page))
    }

    const SITE: &str = "https://site.example/";

    #[test]
    fn hosts_and_addresses_are_taken_the_rest_left() {
        let (t, _) = table(
            "||ads.example^\n||mal.example/x.exe^$all\n||pre.example/dl\n||typed.example^$script\n\
             /banner/*\n||wild.example/*.js\n||party.example^$third-party\n127.0.0.1 hosts.example\n",
        );
        let hosts: Vec<_> = t.addresses.iter().map(|a| (a.host.as_str(), a.path.as_str(), a.page)).collect();
        assert_eq!(
            hosts,
            [
                ("ads.example", "", false),
                ("hosts.example", "", false),
                ("mal.example", "/x.exe", true),
                ("pre.example", "/dl", false)
            ]
        );
        assert_eq!(t.taken.len(), 8, "the addresses, and the rest for the rules");
        assert_eq!(
            t.rules,
            ["||typed.example^$script", "/banner/*", "||wild.example/*.js", "||party.example^$third-party"]
        );
    }

    #[test]
    fn the_rules_ride_in_the_table() {
        let (t, b) = table(
            "||ads.example^\n/banner/*$image\n@@||cdn.example/ok.js\n@@/banner/ok$image\n||ws.example^$websocket\n",
        );
        let v = View::new(&b).expect("a table");
        assert_eq!(
            v.rules_text(),
            "/banner/*$image\n@@||cdn.example/ok.js\n@@/banner/ok$image\n||ws.example^$websocket\n"
        );
        assert!(blocks(&b, "https://ads.example/x", SITE));
        assert!(t.taken.contains("/banner/*$image"));
        assert!(!t.taken.contains("||ws.example^$websocket"), "WebSocket blocks stay in WebKit");
        assert!(
            !t.taken.contains("@@||cdn.example/ok.js"),
            "an exception a WebSocket block could need stays there too"
        );
        assert!(t.narrowed.contains("@@||cdn.example/ok.js"), "but for WebSocket requests alone");
        assert!(t.taken.contains("@@/banner/ok$image"), "one only for images undoes nothing left there");
        assert!(!v.let_be("https://x.example/"));
    }

    #[test]
    fn an_exception_undoes_what_its_pattern_matches() {
        let (_, b) = table(
            "||cdn.example^\n||github.com/evil/x.exe^$all\n@@||cdn.example/lib.js\n@@||github.com/*/contributors$xhr\n",
        );
        assert!(!blocks(&b, "https://cdn.example/lib.js", SITE));
        assert!(!blocks(&b, "https://img.cdn.example/lib.js?v=2", SITE), "below the host too");
        assert!(blocks(&b, "https://cdn.example/other.js", SITE));
        assert!(blocks(&b, "https://github.com/evil/x.exe", SITE));
        assert!(!blocks(&b, "https://github.com/evil/contributors", SITE), "not blocked to begin with");
    }

    #[test]
    fn an_exception_for_sites_or_the_hosts_own_pages_is_kept_to_them() {
        let (_, b) =
            table("||raw.example^\n||git.example^\n@@||raw.example^$domain=view.example\n@@||git.example^$xhr,1p\n");
        assert!(!blocks(&b, "https://raw.example/f", "https://www.view.example/"));
        assert!(blocks(&b, "https://raw.example/f", SITE));
        assert!(!blocks(&b, "https://git.example/api", "https://git.example/repo"));
        assert!(blocks(&b, "https://git.example/api", SITE));
    }

    #[test]
    fn sites_with_page_wide_or_hostless_exceptions_are_let_be() {
        let (t, b) = table("||ads.example^\n@@/banner/*$domain=shop.example\n@@||news.example^$document\n");
        assert_eq!(t.let_be.iter().collect::<Vec<_>>(), ["news.example", "shop.example"]);
        assert!(blocks(&b, "https://ads.example/a.js", "https://blog.example/"));
        assert!(!blocks(&b, "https://ads.example/a.js", "https://www.shop.example/"));
        assert!(!blocks(&b, "https://ads.example/a.js", "https://news.example/today"));
    }

    #[test]
    fn a_lookup_finds_a_host_and_the_domains_above_it() {
        let (_, b) = table("||ads.example^\n||track.net^\n||zz.example^\n");
        assert!(blocks(&b, "https://ads.example/x", SITE));
        assert!(blocks(&b, "https://a.b.ads.example:8443/x?y", SITE));
        assert!(blocks(&b, "http://user@TRACK.net", SITE));
        assert!(!blocks(&b, "https://notads.example/x", SITE));
        assert!(!blocks(&b, "https://ads.example.org/x", SITE));
        assert!(!blocks(&b, "https://example/x", SITE));
    }

    #[test]
    fn an_address_with_a_path_matches_it_and_what_follows_a_separator() {
        let (_, b) = table("||mal.example/dl/x.exe^$all\n||pre.example/get\n");
        assert!(blocks(&b, "https://mal.example/dl/x.exe", SITE));
        assert!(blocks(&b, "https://mal.example/DL/x.exe?v=1", SITE), "paths are not case-sensitive");
        assert!(!blocks(&b, "https://mal.example/dl/x.exe2", SITE));
        assert!(!blocks(&b, "https://mal.example/other", SITE));
        assert!(blocks(&b, "https://pre.example/getter", SITE), "no separator: a prefix");
    }

    #[test]
    fn only_all_blocks_the_page_itself() {
        let (_, b) = table("||ads.example^\n||mal.example^$all\n");
        assert!(!blocks(&b, "https://ads.example/click", "https://ads.example/click"), "a link to it opens");
        assert!(blocks(&b, "https://ads.example/frame", SITE), "a frame of it does not");
        assert!(blocks(&b, "https://mal.example/", "https://mal.example/"));
    }

    #[test]
    fn badfiltered_blocks_are_not_taken() {
        let (t, _) = table("||ads.example^\n||ads.example^$badfilter\n");
        assert!(t.addresses.is_empty());
    }

    #[test]
    fn the_syntax_of_an_exception_pattern() {
        assert!(glob(b"^", b"/x") && glob(b"", b"/x") && glob(b"/*/c", b"/a/b/c"));
        assert!(!glob(b"/*/c", b"/a/b") && glob(b"/a^", b"/a") && !glob(b"/a|", b"/ab") && glob(b"/a|", b"/a"));
    }

    #[test]
    fn a_wildcard_host_is_no_host() {
        let (t, _) = table("||ads.example^\n@@||www.*.com^$domain=shop.example\n@@||com^\n");
        assert!(t.exceptions.is_empty());
        assert!(t.let_be.contains("shop.example"));
    }

    #[test]
    fn a_damaged_table_blocks_nothing() {
        for t in [
            &b""[..],
            b"vergence-table 3 5 0 0\nx\n",
            b"something else\n",
            b"vergence-table 3 x 1 0\n",
            b"vergence-table 3 0 3 0\na\n",
            b"vergence-table 3 0 0 2\na\n",
            b"vergence-table 2 0 0\n||ads.example^\n",
        ] {
            assert!(!blocks(t, "https://ads.example/", SITE));
        }
        assert!(!blocks(&table("||ads.example^\n").1, "not a url", SITE));
    }

    #[test]
    fn many_hosts_are_found_by_halving() {
        let text: String = (0..20_000).map(|i| format!("||h{i}.example^\n@@||h{i}.example/ok\n")).collect();
        let (_, b) = table(&text);
        for i in [0, 1, 9_999, 12_345, 19_999] {
            assert!(blocks(&b, &format!("https://h{i}.example/a"), SITE), "h{i}");
            assert!(!blocks(&b, &format!("https://h{i}.example/ok"), SITE), "h{i}'s exception");
        }
        assert!(!blocks(&b, "https://h20000.example/a", SITE));
    }
}
