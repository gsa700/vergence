//! A filter list's text into the engine-neutral model.
//!
//! The syntax is uBlock Origin's and Adblock Plus's (they agree on almost
//! all of what is carried here), and a hosts file's lines. Network filters:
//! a URL pattern (`||host^`, `|` anchors, `*`, `^`, or a `/regex/`), `@@`
//! for an exception, and `$` options (party, resource types, `domain=`,
//! `important`, `match-case`, `badfilter`). Element hiding: `##` and `#@#`,
//! generic or for some sites. Page-wide exceptions: `@@||host^$document`,
//! `$elemhide`, `$generichide`. Scriptlets: `##+js(...)` and `#@#+js(...)`
//! for the scriptlets the engine has (crate::scriptlet). `!#if` blocks are
//! kept or skipped as a WebKit-based browser would answer them; `! Title:`
//! and `! Expires:` read.

use std::collections::BTreeMap;

/// What a resource is, as filters name it: a set of bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Types(pub u16);

impl Types {
    /// A page loaded in the window itself (`$document`).
    pub const DOCUMENT: Types = Types(1);
    /// A page loaded in a frame (`$subdocument`).
    pub const SUBDOCUMENT: Types = Types(1 << 1);
    pub const IMAGE: Types = Types(1 << 2);
    pub const STYLESHEET: Types = Types(1 << 3);
    pub const SCRIPT: Types = Types(1 << 4);
    pub const FONT: Types = Types(1 << 5);
    pub const MEDIA: Types = Types(1 << 6);
    /// A script's request (`$xmlhttprequest`, fetch).
    pub const XHR: Types = Types(1 << 7);
    pub const WEBSOCKET: Types = Types(1 << 8);
    pub const PING: Types = Types(1 << 9);
    pub const POPUP: Types = Types(1 << 10);
    pub const OTHER: Types = Types(1 << 11);
    /// What a filter with no type names covers: everything but the page
    /// itself and pop-ups (both filter syntaxes agree).
    pub const DEFAULT: Types = Types((1 << 12) - 1 - 1 - (1 << 10));
    /// `$all`: every type.
    pub const ALL: Types = Types((1 << 12) - 1);

    pub fn has(self, t: Types) -> bool {
        self.0 & t.0 != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn with(self, t: Types) -> Types {
        Types(self.0 | t.0)
    }

    pub fn without(self, t: Types) -> Types {
        Types(self.0 & !t.0)
    }

    /// A type's name in a filter's options, or None.
    fn named(name: &str) -> Option<Types> {
        Some(match name {
            "document" | "doc" => Types::DOCUMENT,
            "subdocument" | "frame" => Types::SUBDOCUMENT,
            "image" => Types::IMAGE,
            "stylesheet" | "css" => Types::STYLESHEET,
            "script" => Types::SCRIPT,
            "font" => Types::FONT,
            "media" => Types::MEDIA,
            "xmlhttprequest" | "xhr" => Types::XHR,
            "websocket" => Types::WEBSOCKET,
            "ping" | "beacon" => Types::PING,
            "popup" => Types::POPUP,
            "other" | "object" | "object-subrequest" => Types::OTHER,
            _ => return None,
        })
    }
}

/// Whose resource a filter is about, from the page's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Party {
    /// The page's own site.
    First,
    /// Any other site.
    Third,
}

/// The sites a filter is limited to (`domain=a.com|~b.a.com`, or
/// `a.com,~b.a.com##`): each the site and everything under it; lowercase.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Domains {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

impl Domains {
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }
}

/// A network filter's URL pattern.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pattern {
    /// The filter syntax's own pattern, anchors and all (`||ads.example^`).
    Plain(String),
    /// A regular expression between slashes, without them.
    Regex(String),
}

/// A request blocked, or let through (an exception), by its URL.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Network {
    pub pattern: Pattern,
    pub exception: bool,
    /// Wins over exceptions (`$important`).
    pub important: bool,
    pub match_case: bool,
    pub party: Option<Party>,
    /// None: the default types ([`Types::DEFAULT`]).
    pub types: Option<Types>,
    pub domains: Domains,
    /// The filter's text with `badfilter` taken out, which a `$badfilter`
    /// filter names to cancel it.
    pub text: String,
}

/// Elements hidden by a CSS selector (`##`), or let be (`#@#`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Cosmetic {
    pub selector: String,
    pub exception: bool,
    pub domains: Domains,
}

/// What a page-wide exception turns off on a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PageKind {
    /// Everything (`$document`): the site is let be.
    Document,
    /// All element hiding (`$elemhide`).
    ElemHide,
    /// Element hiding that names no site (`$generichide`).
    GenericHide,
}

/// A page-wide exception for a site and everything under it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PageException {
    pub host: String,
    pub kind: PageKind,
}

/// A list, read.
#[derive(Debug, Clone, Default)]
pub struct List {
    /// `! Title:`.
    pub title: Option<String>,
    /// `! Expires:`, in seconds: how long a copy is good for.
    pub expires: Option<u64>,
    pub network: Vec<Network>,
    pub cosmetic: Vec<Cosmetic>,
    pub page: Vec<PageException>,
    /// The texts `$badfilter` filters cancel (in this list or any other).
    pub badfilters: Vec<String>,
    /// Filters not carried, by why (what they need that the model has not).
    pub not_carried: BTreeMap<&'static str, u32>,
    /// Scriptlet rules for the scriptlets the engine has.
    pub scriptlets: Vec<crate::scriptlet::Scriptlet>,
    /// Scriptlet rules for scriptlets it lacks, by the scriptlet's name
    /// (also counted in `not_carried`).
    pub missing_scriptlets: BTreeMap<String, u32>,
    /// Filters read (comments and blank lines aside).
    pub filters: u32,
}

impl List {
    fn skip(&mut self, why: &'static str) {
        *self.not_carried.entry(why).or_default() += 1;
    }

    /// Filters carried (read less not carried).
    pub fn carried(&self) -> u32 {
        self.filters.saturating_sub(self.not_carried.values().sum())
    }
}

/// Reads a list's text, not trusted with scriptlets that rewrite responses.
pub fn parse(text: &str) -> List {
    parse_with(text, false)
}

/// The files a list names with `!#include` where a WebKit-based browser
/// would read them: each one's line (from 0) and its name.
pub fn includes(text: &str) -> Vec<(usize, String)> {
    let mut kept: Vec<bool> = Vec::new();
    let mut found = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let Some(rest) = line.trim().strip_prefix("!#") else { continue };
        if let Some(name) = rest.strip_prefix("include") {
            if kept.iter().all(|k| *k) {
                found.push((n, name.trim().to_string()));
            }
        } else {
            branch(&mut kept, rest);
        }
    }
    found
}

/// Follows an `!#if`, `!#else` or `!#endif` (`rest`: the line after `!#`).
fn branch(kept: &mut Vec<bool>, rest: &str) {
    if let Some(cond) = rest.strip_prefix("if") {
        kept.push(condition(cond.trim()));
    } else if rest.starts_with("else") {
        if let Some(k) = kept.last_mut() {
            *k = !*k;
        }
    } else if rest.starts_with("endif") {
        kept.pop();
    }
}

/// Reads a list's text; `trusted`: its `trusted-*` scriptlets are taken
/// (uBlock Origin's own lists), else counted and left out.
pub fn parse_with(text: &str, trusted: bool) -> List {
    let mut list = List::default();
    // `!#if` blocks: whether each open one is kept, innermost last.
    let mut kept: Vec<bool> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("!#") {
            if !rest.starts_with("include") {
                branch(&mut kept, rest);
            } else if kept.iter().all(|k| *k) {
                // One nobody put in its place (vergence-web does, one deep).
                list.filters += 1;
                list.skip("included list");
            }
            continue;
        }
        if let Some(c) = line.strip_prefix('!') {
            let c = c.trim();
            if let Some(t) = c.strip_prefix("Title:") {
                list.title = Some(t.trim().to_string());
            } else if let Some(e) = c.strip_prefix("Expires:") {
                list.expires = expires(e);
            }
            continue;
        }
        // An Adblock Plus header ("[Adblock Plus 2.0]"), or a hosts file's comment.
        if line.starts_with('[') || line.starts_with('#') && !line.starts_with("##") && !line.starts_with("#@#") {
            continue;
        }
        list.filters += 1;
        if !kept.iter().all(|k| *k) {
            list.skip("for another browser");
            continue;
        }
        if let Some(host) = hosts_line(line) {
            match host {
                Some(h) => list.network.push(Network {
                    pattern: Pattern::Plain(format!("||{h}^")),
                    exception: false,
                    important: false,
                    match_case: false,
                    party: None,
                    types: None,
                    domains: Domains::default(),
                    text: format!("||{h}^"),
                }),
                None => list.filters -= 1,
            }
            continue;
        }
        match cosmetic_split(line) {
            Some((domains, sep, body)) => cosmetic(&mut list, domains, sep, body, trusted),
            None => network(&mut list, line, trusted),
        }
    }
    list
}

/// The longest `!#if` condition read, and the deepest nesting: real lists'
/// are a few words; past these a line is false (a crafted line of thousands
/// of parentheses would otherwise recurse until the stack overflows and the
/// whole service ends, at every start while the list holds it).
const MAX_CONDITION: usize = 1024;
const MAX_DEPTH: usize = 32;

/// How a WebKit-based browser answers a list's `!#if`: the conditions it
/// meets (Safari's, uBlock's own syntax read) true, the rest false.
fn condition(expr: &str) -> bool {
    if expr.len() > MAX_CONDITION {
        return false;
    }
    let tokens = tokenize(expr);
    // Nested past MAX_DEPTH (parentheses, or `!` upon `!`): false as a whole.
    let (mut open, mut deepest, mut nots) = (0usize, 0usize, 0usize);
    for t in &tokens {
        match t.as_str() {
            "(" => open += 1,
            ")" => open = open.saturating_sub(1),
            _ => {}
        }
        nots = if t == "!" { nots + 1 } else { 0 };
        deepest = deepest.max(open + nots);
    }
    if deepest > MAX_DEPTH {
        return false;
    }
    let mut at = 0;
    or(&tokens, &mut at, 0)
}

fn tokenize(expr: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = expr.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b' ' | b'\t' => i += 1,
            b'(' | b')' | b'!' => {
                out.push((b[i] as char).to_string());
                i += 1;
            }
            b'&' | b'|' => {
                let two = b.get(i + 1) == Some(&b[i]);
                out.push(if b[i] == b'&' { "&&".into() } else { "||".into() });
                i += if two { 2 } else { 1 };
            }
            _ => {
                let start = i;
                while i < b.len() && !b" \t()!&|".contains(&b[i]) {
                    i += 1;
                }
                out.push(expr[start..i].to_string());
            }
        }
    }
    out
}

fn or(t: &[String], at: &mut usize, depth: usize) -> bool {
    let mut v = and(t, at, depth);
    while t.get(*at).is_some_and(|x| x == "||") {
        *at += 1;
        v |= and(t, at, depth);
    }
    v
}

fn and(t: &[String], at: &mut usize, depth: usize) -> bool {
    let mut v = not(t, at, depth);
    while t.get(*at).is_some_and(|x| x == "&&") {
        *at += 1;
        v &= not(t, at, depth);
    }
    v
}

fn not(t: &[String], at: &mut usize, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        // Too deep to be a list's own: false, and nothing more read.
        *at = t.len();
        return false;
    }
    match t.get(*at).map(String::as_str) {
        Some("!") => {
            *at += 1;
            !not(t, at, depth + 1)
        }
        Some("(") => {
            *at += 1;
            let v = or(t, at, depth + 1);
            if t.get(*at).is_some_and(|x| x == ")") {
                *at += 1;
            }
            v
        }
        Some(name) => {
            *at += 1;
            matches!(name, "env_safari" | "ext_ublock" | "cap_user_stylesheet")
        }
        None => false,
    }
}

/// `! Expires: 4 days (update frequency)` in seconds.
fn expires(text: &str) -> Option<u64> {
    let mut words = text.split_whitespace();
    let n: u64 = words.next()?.parse().ok()?;
    let unit = words.next().unwrap_or("days");
    let secs = if unit.starts_with("hour") { 3600 } else { 86_400 };
    Some(n.clamp(1, 365) * secs)
}

/// A hosts file's line: `0.0.0.0 ads.example` gives Some(Some(host)); its
/// own names (localhost and the like) Some(None); any other line None.
fn hosts_line(line: &str) -> Option<Option<String>> {
    let mut words = line.split_whitespace();
    let first = words.next()?;
    if !matches!(first, "0.0.0.0" | "127.0.0.1" | "::" | "::1") {
        return None;
    }
    let host = words.next()?.to_ascii_lowercase();
    let own = matches!(host.as_str(), "localhost" | "localhost.localdomain" | "local" | "broadcasthost" | "0.0.0.0")
        || host.starts_with("ip6-");
    if own || !host.contains('.') || !host.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-') {
        return Some(None);
    }
    Some(Some(host))
}

/// The separators of element hiding and its kin, longest first.
const SEPARATORS: [&str; 8] = ["#@?#", "#@$#", "#@%#", "#@#", "#?#", "#$#", "#%#", "##"];

/// An element-hiding line's sites, separator and body, or None for a
/// network filter.
fn cosmetic_split(line: &str) -> Option<(&str, &'static str, &str)> {
    for (i, _) in line.match_indices('#') {
        for sep in SEPARATORS {
            if line[i..].starts_with(sep) {
                return Some((&line[..i], sep, &line[i + sep.len()..]));
            }
        }
    }
    None
}

/// Selectors the browser's CSS cannot answer (uBlock's and Adblock Plus's
/// procedural ones, and uBlock's own actions).
const PROCEDURAL: [&str; 20] = [
    ":has-text(",
    ":-abp-has(",
    ":-abp-contains(",
    ":-abp-properties(",
    ":contains(",
    ":xpath(",
    ":upward(",
    ":nth-ancestor(",
    ":matches-css(",
    ":matches-css-before(",
    ":matches-css-after(",
    ":matches-attr(",
    ":matches-path(",
    ":matches-prop(",
    ":min-text-length(",
    ":watch-attr(",
    ":others(",
    ":style(",
    ":remove(",
    ":remove-attr(",
];

fn cosmetic(list: &mut List, sites: &str, sep: &'static str, body: &str, trusted: bool) {
    let exception = sep.starts_with("#@");
    match sep {
        "##" | "#@#" => {}
        "#?#" | "#@?#" => return list.skip("procedural element hiding"),
        _ => return list.skip("style injection"),
    }
    if body.starts_with("+js(") {
        return scriptlet(list, sites, body, exception, trusted);
    }
    if body.starts_with('^') {
        return list.skip("HTML filtering");
    }
    if body.is_empty() {
        return list.skip("unreadable");
    }
    if PROCEDURAL.iter().any(|p| body.contains(p)) || body.contains(":if(") || body.contains(":if-not(") {
        return list.skip("procedural element hiding");
    }
    let Some(domains) = cosmetic_domains(sites) else {
        return list.skip("site wildcard or address");
    };
    list.cosmetic.push(Cosmetic { selector: body.to_string(), exception, domains });
}

fn scriptlet(list: &mut List, sites: &str, body: &str, exception: bool, trusted: bool) {
    use crate::scriptlet::{Scriptlet, canonical, is_trusted, split};
    let Some((name, args)) = split(body) else { return list.skip("unreadable") };
    let Some(domains) = cosmetic_domains(sites) else {
        return list.skip("site wildcard or address");
    };
    // `#@#+js()`: every scriptlet off on its sites.
    if name.is_empty() {
        if exception && !domains.include.is_empty() {
            list.scriptlets.push(Scriptlet { name, args, exception, domains });
        } else {
            list.skip("unreadable");
        }
        return;
    }
    let Some(full) = canonical(&name) else {
        let bare = name.strip_suffix(".js").unwrap_or(&name).to_string();
        *list.missing_scriptlets.entry(bare).or_default() += 1;
        return list.skip("scriptlet");
    };
    if is_trusted(full) && !trusted && !exception {
        return list.skip("trusted scriptlet from a list not trusted");
    }
    list.scriptlets.push(Scriptlet { name: full.to_string(), args, exception, domains });
}

/// One site as filters name it: lowercase ASCII, no wildcard; None for what
/// cannot be carried (`example.*`, `/regex/`, a non-ASCII name).
fn site(name: &str) -> Option<String> {
    let s = name.trim().to_ascii_lowercase();
    let s = s.strip_prefix("*.").unwrap_or(&s);
    let ok = !s.is_empty()
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-' || c == b'_')
        && !s.starts_with('.')
        && !s.ends_with('.');
    ok.then(|| s.to_string())
}

/// `a.com,~b.a.com` (element hiding's sites).
fn cosmetic_domains(sites: &str) -> Option<Domains> {
    split_domains(sites, ',')
}

/// Sites split by `by`. A site that cannot be carried (`example.*`) is left
/// out and the rest kept; None only when every site it named was such, so
/// the filter would otherwise reach every site.
fn split_domains(text: &str, by: char) -> Option<Domains> {
    let mut d = Domains::default();
    let mut lost_include = false;
    for part in text.split(by).map(str::trim).filter(|p| !p.is_empty()) {
        let (neg, name) = match part.strip_prefix('~') {
            Some(n) => (true, n),
            None => (false, part),
        };
        match site(name) {
            Some(s) if neg => d.exclude.push(s),
            Some(s) => d.include.push(s),
            None => lost_include |= !neg,
        }
    }
    if lost_include && d.include.is_empty() { None } else { Some(d) }
}

/// Options that change what is done with a request in ways the model has
/// not (a redirect, a rewritten URL, a header): the filter is not carried.
const NOT_CARRIED: [(&str, &str); 26] = [
    ("redirect", "redirect"),
    ("redirect-rule", "redirect"),
    ("rewrite", "redirect"),
    ("empty", "redirect"),
    ("mp4", "redirect"),
    ("removeparam", "removed parameter"),
    ("queryprune", "removed parameter"),
    ("urltransform", "removed parameter"),
    ("uritransform", "removed parameter"),
    ("urlskip", "removed parameter"),
    ("csp", "content security policy"),
    ("inline-script", "content security policy"),
    ("inline-font", "content security policy"),
    ("replace", "replaced content"),
    ("header", "response header"),
    ("permissions", "permissions policy"),
    ("denyallow", "other option"),
    ("to", "other option"),
    ("method", "other option"),
    ("ipaddress", "other option"),
    ("popunder", "other option"),
    ("genericblock", "other option"),
    ("sitekey", "other option"),
    ("webrtc", "other option"),
    ("cname", "other option"),
    ("specifichide", "other option"),
];

fn network(list: &mut List, line: &str, trusted: bool) {
    let (exception, rest) = match line.strip_prefix("@@") {
        Some(r) => (true, r),
        None => (false, line),
    };
    // `replace=` comes last in the lists and its value may hold `$` and
    // escaped commas: everything after it is the value.
    let (rest, replace) = match rest.find("replace=") {
        Some(i) if rest[..i].contains('$') => {
            (rest[..i].trim_end_matches([',', '$']), Some(&rest[i + "replace=".len()..]))
        }
        _ => (rest, None),
    };
    if replace.is_some() && !rest.contains('$') {
        // Only `replace=` as an option: the filter is its pattern and it.
        return replaced(list, rest, &[], replace.unwrap_or(""), exception, trusted);
    }
    let (pattern_text, options) = split_options(rest);
    if let Some(value) = replace {
        let opts: Vec<&str> = options.map(|o| o.collect()).unwrap_or_default();
        return replaced(list, pattern_text, &opts, value, exception, trusted);
    }
    let mut n = Network {
        pattern: Pattern::Plain(String::new()),
        exception,
        important: false,
        match_case: false,
        party: None,
        types: None,
        domains: Domains::default(),
        text: String::new(),
    };
    let mut positive = Types(0);
    let mut negative = Types(0);
    let mut page: Vec<PageKind> = Vec::new();
    let mut badfilter = false;
    let mut kept_options: Vec<&str> = Vec::new();
    for opt in options.map(|o| o.collect::<Vec<_>>()).unwrap_or_default() {
        let opt = opt.trim();
        if opt.is_empty() {
            continue;
        }
        if opt == "badfilter" {
            badfilter = true;
            continue;
        }
        kept_options.push(opt);
        let (neg, name) = match opt.strip_prefix('~') {
            Some(n) => (true, n),
            None => (false, opt),
        };
        let (key, value) = match name.split_once('=') {
            Some((k, v)) => (k, Some(v)),
            None => (name, None),
        };
        match key {
            "third-party" | "3p" | "strict3p" => n.party = Some(if neg { Party::First } else { Party::Third }),
            "first-party" | "1p" | "strict1p" => n.party = Some(if neg { Party::Third } else { Party::First }),
            "important" => n.important = true,
            "match-case" => n.match_case = true,
            "domain" | "from" => match value.and_then(|v| split_domains(v, '|')) {
                Some(d) => n.domains = d,
                None => return list.skip("site wildcard or address"),
            },
            "all" => positive = positive.with(Types::ALL),
            "elemhide" | "ehide" if exception => page.push(PageKind::ElemHide),
            "generichide" | "ghide" if exception => page.push(PageKind::GenericHide),
            "document" | "doc" if exception && !neg => page.push(PageKind::Document),
            "_" | "__" => {}
            k => match Types::named(k) {
                Some(t) if neg => negative = negative.with(t),
                Some(t) => positive = positive.with(t),
                None => {
                    let why = NOT_CARRIED.iter().find(|(name, _)| *name == k).map_or("unknown option", |(_, why)| why);
                    return list.skip(why);
                }
            },
        }
    }
    let text = if exception { format!("@@{pattern_text}") } else { pattern_text.to_string() };
    n.text = if kept_options.is_empty() { text } else { format!("{text}${}", kept_options.join(",")) };
    if badfilter {
        list.badfilters.push(n.text);
        return;
    }
    n.pattern = match pattern_text.strip_prefix('/').and_then(|p| p.strip_suffix('/')) {
        Some(re) if !re.is_empty() => Pattern::Regex(re.to_string()),
        _ => Pattern::Plain(pattern_text.to_string()),
    };
    if !page.is_empty() {
        let Some(host) = page_host(pattern_text) else {
            return list.skip("page exception not for a site");
        };
        for kind in page {
            list.page.push(PageException { host: host.clone(), kind });
        }
        // `$document` with other types too: the other types an exception as well.
        if positive.without(Types::DOCUMENT).is_empty() {
            return;
        }
        positive = positive.without(Types::DOCUMENT);
    }
    n.types = if !positive.is_empty() {
        Some(positive.without(negative))
    } else if !negative.is_empty() {
        Some(Types::DEFAULT.without(negative))
    } else {
        None
    };
    if n.types.is_some_and(Types::is_empty) {
        return list.skip("no type left");
    }
    list.network.push(n);
}

/// A filter's pattern and its options, split at the `$` that starts them.
fn split_options(rest: &str) -> (&str, Option<std::str::Split<'_, char>>) {
    // A regex's own `$` (its end anchor) is not the options' start: the
    // options come after the closing slash.
    let search_from = if rest.starts_with('/') { rest.rfind('/').unwrap_or(0) } else { 0 };
    match rest[search_from..].rfind('$') {
        Some(i) => {
            let at = search_from + i;
            let opts = &rest[at + 1..];
            let looks = opts
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '~' || c == '_' || c == '3' || c == '1');
            if looks { (&rest[..at], Some(opts.split(','))) } else { (rest, None) }
        }
        None => (rest, None),
    }
}

/// A filter that rewrites a response's text (`$replace=/find/replacement/`,
/// which only Firefox can do in its network): carried, from a trusted list,
/// as scriptlets that rewrite the matching fetch and XMLHttpRequest
/// responses in the page, for script requests (`$xhr`) on a site the filter
/// names (`1p` with a host, or `domain=`). Anything else is counted.
fn replaced(list: &mut List, pattern: &str, opts: &[&str], value: &str, exception: bool, trusted: bool) {
    use crate::scriptlet::Scriptlet;
    if exception || !trusted {
        return list.skip("replaced content");
    }
    let mut xhr = false;
    let mut first_party = false;
    let mut domains = Domains::default();
    for o in opts.iter().map(|o| o.trim()).filter(|o| !o.is_empty()) {
        match o.split_once('=') {
            Some(("domain" | "from", v)) => match split_domains(v, '|') {
                Some(d) => domains = d,
                None => return list.skip("site wildcard or address"),
            },
            _ => match o {
                "xhr" | "xmlhttprequest" => xhr = true,
                "1p" | "first-party" | "strict1p" => first_party = true,
                _ => return list.skip("replaced content"),
            },
        }
    }
    // The page's site: the filter's own host for a first-party filter.
    let host = pattern.strip_prefix("||").and_then(|h| site(h.split(['/', '^', '*', '?', '|']).next().unwrap_or("")));
    if domains.include.is_empty()
        && let (true, Some(h)) = (first_party, host)
    {
        domains.include.push(h);
    }
    let Some((find, replacement, flags)) = replace_parts(value) else { return list.skip("replaced content") };
    if !xhr || domains.include.is_empty() {
        return list.skip("replaced content");
    }
    // Which requests: the pattern as text (anchors taken off), or a regex
    // where it has wildcards.
    let p = pattern.trim_start_matches('|').trim_end_matches(['|', '^']);
    let url = if p.contains(['*', '^']) {
        let re: String = p
            .chars()
            .map(|c| match c {
                '*' => ".*".to_string(),
                '^' => "[^\\w.%-]".to_string(),
                c if ".+?()[]{}|\\$/".contains(c) => format!("\\{c}"),
                c => c.to_string(),
            })
            .collect();
        format!("/{re}/")
    } else {
        p.to_string()
    };
    let find = format!("/{find}/{flags}");
    for name in ["trusted-replace-fetch-response", "trusted-replace-xhr-response"] {
        list.scriptlets.push(Scriptlet {
            name: name.to_string(),
            args: vec![find.clone(), replacement.clone(), url.clone()],
            exception: false,
            domains: domains.clone(),
        });
    }
}

/// `/find/replacement/flags` split at its unescaped slashes; the
/// replacement's escapes (`\/`, `\,`) taken off.
fn replace_parts(value: &str) -> Option<(String, String, String)> {
    let v = value.strip_prefix('/')?;
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(n) = chars.next() {
                    cur.push('\\');
                    cur.push(n);
                }
            }
            '/' if parts.len() < 2 => parts.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    parts.push(cur);
    if parts.len() != 3 || parts[0].is_empty() {
        return None;
    }
    let unescape = |s: &str| s.replace("\\/", "/").replace("\\,", ",").replace("\\$", "$");
    let flags: String = parts[2].chars().filter(|c| "gimsuy".contains(*c)).collect();
    Some((parts[0].replace("\\,", ","), unescape(&parts[1]), flags))
}

/// The site a page-wide exception names (`||example.com^`), lowercase.
fn page_host(pattern: &str) -> Option<String> {
    let h = pattern.strip_prefix("||")?;
    let h = h.strip_suffix('|').unwrap_or(h);
    let h = h.strip_suffix('^').unwrap_or(h);
    let h = h.strip_suffix('/').unwrap_or(h);
    site(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_condition_too_deep_or_long_is_false_not_a_crash() {
        let deep = format!("{}env_safari", "(".repeat(200_000));
        assert!(!condition(&deep));
        let nots = format!("{}env_safari", "! ".repeat(100));
        assert!(!condition(&nots));
        let nested = format!("{}env_safari{}", "(".repeat(20), ")".repeat(20));
        assert!(condition(&nested), "real nesting still read");
        let list = format!("!#if {}\n||ads.example^\n!#endif\n", "(".repeat(300_000));
        let _ = parse(&list);
    }

    fn one(line: &str) -> List {
        parse(line)
    }

    #[test]
    fn network_filters_and_their_options() {
        let l = one("||ads.example^$third-party,script,domain=a.com|~b.a.com");
        let n = &l.network[0];
        assert_eq!(n.pattern, Pattern::Plain("||ads.example^".into()));
        assert_eq!(n.party, Some(Party::Third));
        assert_eq!(n.types, Some(Types::SCRIPT));
        assert_eq!(n.domains.include, vec!["a.com"]);
        assert_eq!(n.domains.exclude, vec!["b.a.com"]);
        assert!(!n.exception);

        let l = one("@@||cdn.example/lib.js$~third-party,important");
        let n = &l.network[0];
        assert!(n.exception && n.important);
        assert_eq!(n.party, Some(Party::First));

        let l = one("/banner/*/img^$~image,~script");
        assert_eq!(l.network[0].types, Some(Types::DEFAULT.without(Types::IMAGE).without(Types::SCRIPT)));
    }

    #[test]
    fn regexes_keep_their_own_dollar() {
        let l = one(r"/^https?:\/\/ads\.[a-z]+\/x$/$script");
        assert_eq!(l.network[0].pattern, Pattern::Regex(r"^https?:\/\/ads\.[a-z]+\/x$".into()));
        assert_eq!(l.network[0].types, Some(Types::SCRIPT));
    }

    #[test]
    fn element_hiding() {
        let l = one("example.com,~sub.example.com##.ad-box\n##.banner\nexample.org#@#.banner");
        assert_eq!(l.cosmetic.len(), 3);
        assert_eq!(l.cosmetic[0].domains.include, vec!["example.com"]);
        assert_eq!(l.cosmetic[0].domains.exclude, vec!["sub.example.com"]);
        assert!(l.cosmetic[1].domains.is_empty());
        assert!(l.cosmetic[2].exception);
    }

    #[test]
    fn what_is_not_carried_is_counted() {
        let text = "example.com##+js(trusted-set-attr, x, 1)\n\
                    example.com##.x:has-text(Ad)\n\
                    ||a.example^$redirect=noop.js\n\
                    ||b.example^$removeparam=utm\n\
                    example.*##.ad\n\
                    example.com#$#body { color: red }\n\
                    ||c.example^$frobnicate";
        let l = one(text);
        assert_eq!(l.filters, 7);
        assert_eq!(l.carried(), 0);
        assert_eq!(l.not_carried["scriptlet"], 1);
        assert_eq!(l.not_carried["procedural element hiding"], 1);
        assert_eq!(l.not_carried["redirect"], 1);
        assert_eq!(l.not_carried["removed parameter"], 1);
        assert_eq!(l.not_carried["site wildcard or address"], 1);
        assert_eq!(l.not_carried["style injection"], 1);
        assert_eq!(l.not_carried["unknown option"], 1);
    }

    #[test]
    fn a_wildcard_site_left_out_the_rest_kept() {
        let l = one("a.com,b.*,c.com##.ad\nb.*##.only");
        assert_eq!(l.cosmetic.len(), 1);
        assert_eq!(l.cosmetic[0].domains.include, vec!["a.com", "c.com"]);
        assert_eq!(l.not_carried["site wildcard or address"], 1);
    }

    #[test]
    fn page_exceptions() {
        let l = one("@@||shop.example^$document\n@@||news.example^$generichide\n@@||x.example^$elemhide,script");
        assert_eq!(l.page.len(), 3);
        assert_eq!(l.page[0], PageException { host: "shop.example".into(), kind: PageKind::Document });
        assert_eq!(l.page[1].kind, PageKind::GenericHide);
        assert_eq!(l.page[2].kind, PageKind::ElemHide);
        // elemhide with script: the script exception kept too.
        assert_eq!(l.network.len(), 1);
        assert_eq!(l.network[0].types, Some(Types::SCRIPT));
    }

    #[test]
    fn conditions_and_headers() {
        let text = "[Adblock Plus 2.0]\n! Title: Test list\n! Expires: 4 days (update frequency)\n\
                    !#if env_firefox\n||firefox.example^\n!#else\n||other.example^\n!#endif\n\
                    !#if (env_safari || env_chromium) && !false\n||safari.example^\n!#endif";
        let l = one(text);
        assert_eq!(l.title.as_deref(), Some("Test list"));
        assert_eq!(l.expires, Some(4 * 86_400));
        let pats: Vec<_> = l.network.iter().map(|n| n.text.clone()).collect();
        assert_eq!(pats, vec!["||other.example^", "||safari.example^"]);
        assert_eq!(l.not_carried["for another browser"], 1);
    }

    #[test]
    fn hosts_files() {
        let l = one("# a hosts file\n127.0.0.1 localhost\n0.0.0.0 ads.example\n0.0.0.0 tracker.example # note");
        assert_eq!(l.filters, 2);
        assert_eq!(l.network[0].text, "||ads.example^");
        assert_eq!(l.network[1].text, "||tracker.example^");
    }

    #[test]
    fn badfilter_names_the_filter() {
        let l = one("||ads.example^$script,badfilter");
        assert!(l.network.is_empty());
        assert_eq!(l.badfilters, vec!["||ads.example^$script"]);
    }

    #[test]
    fn nothing_panics_on_junk() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let alphabet = b"|^*$@#~,=/.!:()[]+abcAZ09- \t\\\"'";
        for _ in 0..20_000 {
            let mut s = String::new();
            for _ in 0..(seed % 40) {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                s.push(alphabet[(seed % alphabet.len() as u64) as usize] as char);
            }
            let _ = parse(&s);
        }
    }
}
