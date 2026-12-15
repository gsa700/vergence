//! Scriptlet rules (`example.com##+js(name, args...)`), Protection milestone 2.
//!
//! A scriptlet is a small script run in a page's own world before its
//! scripts, named by a rule with its arguments: it defuses or rewrites what
//! the page would use to show ads (a player response's ad fields pruned, a
//! constant set, a timer defused). The rules are the lists' data; the
//! scriptlets themselves are the engine's own (vergence-web's scriptlets.js),
//! so only the names it has ([`canonical`]) are carried. The others are
//! counted by name, so the settings page can say what is missing.
//!
//! [`groups`] turns the rules of every list into what an engine injects:
//! for each set of sites, the calls to run there, exceptions applied.

use std::collections::BTreeMap;

use crate::parse::{Domains, List};

/// A scriptlet rule as read.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Scriptlet {
    /// The scriptlet's full name ([`canonical`]); empty for an exception
    /// that turns every scriptlet off on its sites (`#@#+js()`).
    pub name: String,
    pub args: Vec<String>,
    /// `#@#+js(...)`: not run on these sites.
    pub exception: bool,
    pub domains: Domains,
}

/// The scriptlets the engine has, under every name the lists use for them:
/// (name as written, full name). Trusted ones (`trusted-*`) can rewrite any
/// response, so they are taken only from lists marked trusted.
const NAMES: &[(&str, &str)] = &[
    ("set-constant", "set-constant"),
    ("set", "set-constant"),
    ("abort-on-property-read", "abort-on-property-read"),
    ("aopr", "abort-on-property-read"),
    ("abort-on-property-write", "abort-on-property-write"),
    ("aopw", "abort-on-property-write"),
    ("abort-current-script", "abort-current-script"),
    ("acs", "abort-current-script"),
    ("abort-current-inline-script", "abort-current-script"),
    ("acis", "abort-current-script"),
    ("addEventListener-defuser", "addEventListener-defuser"),
    ("aeld", "addEventListener-defuser"),
    ("prevent-addEventListener", "addEventListener-defuser"),
    ("no-setTimeout-if", "no-setTimeout-if"),
    ("nostif", "no-setTimeout-if"),
    ("prevent-setTimeout", "no-setTimeout-if"),
    ("setTimeout-defuser", "no-setTimeout-if"),
    ("no-setInterval-if", "no-setInterval-if"),
    ("nosiif", "no-setInterval-if"),
    ("prevent-setInterval", "no-setInterval-if"),
    ("setInterval-defuser", "no-setInterval-if"),
    ("no-window-open-if", "no-window-open-if"),
    ("nowoif", "no-window-open-if"),
    ("prevent-window-open", "no-window-open-if"),
    ("window.open-defuser", "no-window-open-if"),
    ("no-fetch-if", "no-fetch-if"),
    ("prevent-fetch", "no-fetch-if"),
    ("no-xhr-if", "no-xhr-if"),
    ("prevent-xhr", "no-xhr-if"),
    ("json-prune", "json-prune"),
    ("json-prune-fetch-response", "json-prune-fetch-response"),
    ("json-prune-xhr-response", "json-prune-xhr-response"),
    ("trusted-replace-fetch-response", "trusted-replace-fetch-response"),
    ("trusted-rpfr", "trusted-replace-fetch-response"),
    ("trusted-replace-xhr-response", "trusted-replace-xhr-response"),
    ("trusted-rpxr", "trusted-replace-xhr-response"),
    ("trusted-prevent-dom-bypass", "trusted-prevent-dom-bypass"),
    ("remove-node-text", "remove-node-text"),
    ("rmnt", "remove-node-text"),
    ("set-local-storage-item", "set-local-storage-item"),
    ("remove-cookie", "remove-cookie"),
    ("cookie-remover", "remove-cookie"),
    ("href-sanitizer", "href-sanitizer"),
    ("nano-setTimeout-booster", "nano-setTimeout-booster"),
    ("nano-stb", "nano-setTimeout-booster"),
    ("nano-setInterval-booster", "nano-setInterval-booster"),
    ("nano-sib", "nano-setInterval-booster"),
    ("nowebrtc", "nowebrtc"),
    ("no-requestAnimationFrame-if", "no-requestAnimationFrame-if"),
    ("norafif", "no-requestAnimationFrame-if"),
    ("noeval", "noeval"),
    ("remove-attr", "remove-attr"),
    ("ra", "remove-attr"),
    ("remove-class", "remove-class"),
    ("rc", "remove-class"),
    // Rewrites a page's own scripts: trusted lists only, whatever the name.
    ("trusted-replace-node-text", "trusted-replace-node-text"),
    ("trusted-rpnt", "trusted-replace-node-text"),
    ("replace-node-text", "trusted-replace-node-text"),
    ("rpnt", "trusted-replace-node-text"),
    ("trusted-edit-inbound-object", "trusted-edit-inbound-object"),
    ("json-edit-fetch-response", "json-edit-fetch-response"),
];

/// A scriptlet's full name, if the engine has it (`.js` taken off).
pub fn canonical(name: &str) -> Option<&'static str> {
    let name = name.trim();
    let name = name.strip_suffix(".js").unwrap_or(name);
    NAMES.iter().find(|(n, _)| *n == name).map(|(_, full)| *full)
}

/// Whether a scriptlet may only come from a trusted list.
pub fn is_trusted(name: &str) -> bool {
    name.starts_with("trusted-")
}

/// A rule's text between `+js(` and `)` split into the name and arguments:
/// separated by commas, a comma inside quotes or escaped (`\,`) kept, an
/// argument wholly in matching quotes unquoted. None for an unclosed rule.
pub fn split(body: &str) -> Option<(String, Vec<String>)> {
    let inner = body.strip_prefix("+js(")?.strip_suffix(')')?;
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&',') => {
                cur.push(',');
                chars.next();
            }
            '\'' | '"' if quote.is_none() && cur.trim().is_empty() => {
                quote = Some(c);
                cur.push(c);
            }
            c if Some(c) == quote => {
                quote = None;
                cur.push(c);
            }
            ',' if quote.is_none() => parts.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    parts.push(cur);
    let mut parts = parts.into_iter().map(|p| {
        let p = p.trim();
        let q = p.chars().next().filter(|c| *c == '\'' || *c == '"');
        match q {
            Some(q) if p.len() >= 2 && p.ends_with(q) => p[1..p.len() - 1].to_string(),
            _ => p.to_string(),
        }
    });
    let name = parts.next().unwrap_or_default();
    Some((name, parts.collect()))
}

/// What an engine injects for a set of sites: the calls to run there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The sites (each with what is under it) where it runs; empty: every site.
    pub allow: Vec<String>,
    /// Sites where it never runs (each with what is under it).
    pub block: Vec<String>,
    /// Each call: the scriptlet's full name and its arguments.
    pub calls: Vec<(String, Vec<String>)>,
}

/// Whether `host` is `domain` or under it.
fn under(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|h| h.ends_with('.'))
}

/// The rules of every list as groups of calls by the sites they run on.
/// An exception for one scriptlet (same name and arguments) on a site keeps
/// it off there; `#@#+js()` keeps every scriptlet off its sites; a generic
/// exception (no sites) drops the rule everywhere. Identical calls for the
/// same sites are run once.
pub fn groups(lists: &[&List]) -> Vec<Group> {
    use std::collections::HashMap;
    let rules: Vec<&Scriptlet> = lists.iter().flat_map(|l| l.scriptlets.iter()).take(MAX_RULES).collect();
    // Exceptions by the call they are for (looked up, not scanned for each
    // rule: a crafted list's work grew with the square of its size), the
    // sites every call is kept off, at most MAX_SITES of each.
    let mut except: HashMap<(&str, &[String]), Off> = HashMap::new();
    let mut all_off: Vec<&str> = Vec::new();
    for e in rules.iter().filter(|r| r.exception) {
        if e.name.is_empty() {
            all_off.extend(e.domains.include.iter().map(String::as_str).take(MAX_SITES - all_off.len().min(MAX_SITES)));
            continue;
        }
        let x = except.entry((e.name.as_str(), e.args.as_slice())).or_default();
        if e.domains.include.is_empty() {
            x.0 = true;
        }
        let room = MAX_SITES - x.1.len().min(MAX_SITES);
        x.1.extend(e.domains.include.iter().map(String::as_str).take(room));
    }
    all_off.sort_unstable();
    all_off.dedup();
    let mut by_sites: BTreeMap<(Vec<String>, Vec<String>), Calls> = BTreeMap::new();
    for r in rules.iter().filter(|r| !r.exception) {
        let off = except.get(&(r.name.as_str(), r.args.as_slice()));
        if off.is_some_and(|(everywhere, _)| *everywhere) {
            continue;
        }
        let mut allow = r.domains.include.clone();
        let mut block = r.domains.exclude.clone();
        block.extend(off.into_iter().flat_map(|(_, sites)| sites.iter().map(|s| s.to_string())));
        block.extend(all_off.iter().map(|s| s.to_string()));
        // A site allowed but turned off for this call (or all calls): not allowed.
        allow.retain(|a| !block.iter().any(|b| under(a, b)));
        if !r.domains.include.is_empty() && allow.is_empty() {
            continue;
        }
        allow.sort();
        allow.dedup();
        block.retain(|b| allow.is_empty() || allow.iter().any(|a| under(b, a)));
        block.sort();
        block.dedup();
        let (calls, seen) = by_sites.entry((allow, block)).or_default();
        let call = (r.name.clone(), r.args.clone());
        if seen.insert(call.clone()) {
            calls.push(call);
        }
    }
    // Groups with no sites of their own run on every page, each its own
    // script: at most MAX_GENERIC of them (a crafted list could add thousands,
    // megabytes injected into every page).
    let mut generic = 0;
    by_sites
        .into_iter()
        .filter(|((allow, _), _)| {
            if allow.is_empty() {
                generic += 1;
                generic <= MAX_GENERIC
            } else {
                true
            }
        })
        .map(|((allow, block), (calls, _))| Group { allow, block, calls })
        .collect()
}

/// An exception's reach: everywhere, or these sites.
type Off<'a> = (bool, Vec<&'a str>);
/// A group's calls in order, and the same calls as a set (each run once).
type Calls = (Vec<(String, Vec<String>)>, std::collections::HashSet<(String, Vec<String>)>);

/// The most scriptlet rules read from every list together, and the sites one
/// exception (or `#@#+js()`) may keep its calls off: uBlock's own lists hold
/// a few thousand rules and a handful of such sites; past these a list is
/// not one to follow (its work would grow with each rule).
const MAX_RULES: usize = 50_000;
const MAX_SITES: usize = 2_000;
const MAX_GENERIC: usize = 200;

/// An argument as one field of a line: backslash, tab and line breaks escaped.
fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

/// Groups kept as text (so an engine has them at once when it starts, before
/// the lists are read again): a `G` line with its sites, then a `C` line per
/// call, fields split by tabs.
pub fn to_text(groups: &[Group]) -> String {
    let mut out = String::new();
    for g in groups {
        out.push_str(&format!("G\t{}\t{}\n", g.allow.join(","), g.block.join(",")));
        for (name, args) in &g.calls {
            out.push_str("C\t");
            out.push_str(&escape(name));
            for a in args {
                out.push('\t');
                out.push_str(&escape(a));
            }
            out.push('\n');
        }
    }
    out
}

/// Groups read back from [`to_text`] (a line it cannot read is skipped).
pub fn from_text(text: &str) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    let sites = |s: &str| s.split(',').filter(|x| !x.is_empty()).map(String::from).collect::<Vec<_>>();
    for line in text.lines() {
        let mut fields = line.split('\t');
        match fields.next() {
            Some("G") => {
                let (allow, block) = (fields.next().unwrap_or(""), fields.next().unwrap_or(""));
                out.push(Group { allow: sites(allow), block: sites(block), calls: Vec::new() });
            }
            Some("C") => {
                let (Some(g), Some(name)) = (out.last_mut(), fields.next()) else { continue };
                g.calls.push((unescape(name), fields.map(unescape).collect()));
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_with;

    #[test]
    fn groups_kept_as_text_come_back_the_same() {
        let g = vec![
            Group {
                allow: vec!["a.example".into(), "b.example".into()],
                block: vec!["x.a.example".into()],
                calls: vec![("set-constant".into(), vec!["a.b".into(), "undefined".into()])],
            },
            Group {
                allow: vec![],
                block: vec![],
                calls: vec![("trusted-replace-xhr-response".into(), vec!["a\tb\\n".into(), "".into(), "/x/".into()])],
            },
        ];
        assert_eq!(from_text(&to_text(&g)), g);
    }

    #[test]
    fn names_are_made_full() {
        assert_eq!(canonical("aopr"), Some("abort-on-property-read"));
        assert_eq!(canonical("set.js"), Some("set-constant"));
        assert_eq!(canonical("trusted-rpfr"), Some("trusted-replace-fetch-response"));
        assert_eq!(canonical("no-such-thing"), None);
    }

    #[test]
    fn arguments_split_as_the_lists_write_them() {
        assert_eq!(
            split("+js(set, ytInitialPlayerResponse.adPlacements, undefined)"),
            Some(("set".into(), vec!["ytInitialPlayerResponse.adPlacements".into(), "undefined".into()]))
        );
        assert_eq!(
            split("+js(trusted-rpfr, '\"adPlacements\"', '\"no_ads\"', player?)"),
            Some(("trusted-rpfr".into(), vec!["\"adPlacements\"".into(), "\"no_ads\"".into(), "player?".into()]))
        );
        // An escaped comma stays in its argument; an empty argument is kept.
        assert_eq!(
            split("+js(trusted-replace-xhr-response, /a{2\\,4}/, , /player/)"),
            Some(("trusted-replace-xhr-response".into(), vec!["/a{2,4}/".into(), "".into(), "/player/".into()]))
        );
        assert_eq!(split("+js()"), Some((String::new(), vec![])));
        assert_eq!(split("+js(unclosed"), None);
    }

    #[test]
    fn trusted_scriptlets_only_from_trusted_lists() {
        let text = "example.org##+js(trusted-rpfr, a, b)\nexample.org##+js(set, x, 1)\n";
        let untrusted = parse_with(text, false);
        assert_eq!(untrusted.scriptlets.len(), 1);
        assert_eq!(untrusted.not_carried.get("trusted scriptlet from a list not trusted"), Some(&1));
        let trusted = parse_with(text, true);
        assert_eq!(trusted.scriptlets.len(), 2);
        assert_eq!(trusted.scriptlets[0].name, "trusted-replace-fetch-response");
    }

    #[test]
    fn scriptlets_we_lack_are_counted_by_name() {
        let l = parse_with("example.org##+js(trusted-set-attr, a, b, c)\n", true);
        assert!(l.scriptlets.is_empty());
        assert_eq!(l.missing_scriptlets.get("trusted-set-attr"), Some(&1));
    }

    #[test]
    fn replacing_a_scripts_text_is_trusted_by_any_name() {
        for name in ["rpnt", "replace-node-text", "trusted-rpnt"] {
            let text = format!("example.org##+js({name}, script, a, b)\n");
            assert!(parse_with(&text, false).scriptlets.is_empty(), "{name}");
            let t = parse_with(&text, true);
            assert_eq!(t.scriptlets[0].name, "trusted-replace-node-text", "{name}");
        }
    }

    #[test]
    fn replace_filters_become_response_rewrites() {
        let text = "||youtube.com/youtubei/v1/get_watch?$xhr,1p,replace=/\"adPlacements\"/\"no_ads\"/\n\
                    ||www.youtube.com/s/_/js/$script,xhr,replace=/a/b/\n\
                    ||a.example/x^*y$xhr,domain=b.example,replace=/\\/ad\\//\\/no\\//g\n";
        let l = parse_with(text, true);
        assert_eq!(l.scriptlets.len(), 4);
        let s = &l.scriptlets[0];
        assert_eq!(s.name, "trusted-replace-fetch-response");
        assert_eq!(s.domains.include, vec!["youtube.com".to_string()]);
        assert_eq!(
            s.args,
            vec!["/\"adPlacements\"/".to_string(), "\"no_ads\"".into(), "youtube.com/youtubei/v1/get_watch?".into()]
        );
        assert_eq!(l.scriptlets[1].name, "trusted-replace-xhr-response");
        // A page resource (script) cannot be rewritten in the page: counted.
        assert_eq!(l.not_carried.get("replaced content"), Some(&1));
        // domain= names the site; wildcards make the address a regex; the
        // replacement's escaped slashes taken off, the flags kept.
        let w = &l.scriptlets[2];
        assert_eq!(w.domains.include, vec!["b.example".to_string()]);
        assert_eq!(w.args[0], "/\\/ad\\//g");
        assert_eq!(w.args[1], "/no/");
        assert!(w.args[2].starts_with('/') && w.args[2].contains(".*"));
        // Not from a trusted list: none.
        assert!(parse_with(text, false).scriptlets.is_empty());
    }

    #[test]
    fn groups_apply_exceptions() {
        let l = parse_with(
            "a.example,b.example##+js(set, x, 1)\n\
             b.example#@#+js(set, x, 1)\n\
             c.example##+js(aopr, y)\n\
             c.example#@#+js()\n\
             ##+js(nowebrtc)\n\
             d.example##+js(aopr, z)\n\
             d.example##+js(set, w, 0)\n",
            false,
        );
        let g = groups(&[&l]);
        let find =
            |allow: &[&str]| g.iter().find(|g| g.allow == allow.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        // b.example's exception takes it out of the rule's sites.
        assert_eq!(find(&["a.example"]).unwrap().calls, vec![("set-constant".into(), vec!["x".into(), "1".into()])]);
        // Every scriptlet off on c.example: its rule is gone, and the generic one skips it.
        assert!(find(&["c.example"]).is_none());
        let generic = find(&[]).unwrap();
        assert_eq!(generic.block, vec!["c.example".to_string()]);
        // Two calls on one site run together.
        assert_eq!(find(&["d.example"]).unwrap().calls.len(), 2);
    }
}

/// The real lists (a folder of them in `VERGENCE_REAL_LISTS`, as Protection
/// keeps them): how many scriptlet rules are carried, the groups they make,
/// and what is missing. Run by hand: `cargo test -p vergence-filter -- --ignored`.
#[cfg(test)]
mod real {
    #[test]
    #[ignore]
    fn real_lists() {
        let Ok(dir) = std::env::var("VERGENCE_REAL_LISTS") else { return };
        let mut lists = Vec::new();
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".txt") {
                continue;
            }
            let text = std::fs::read_to_string(e.path()).unwrap();
            lists.push(crate::parse::parse_with(&text, name.starts_with("ublock-")));
        }
        let refs: Vec<_> = lists.iter().collect();
        let rules: usize = lists.iter().map(|l| l.scriptlets.len()).sum();
        let groups = super::groups(&refs);
        let mut missing: std::collections::BTreeMap<&str, u32> = Default::default();
        for l in &lists {
            for (n, c) in &l.missing_scriptlets {
                *missing.entry(n).or_default() += c;
            }
        }
        let mut missing: Vec<_> = missing.into_iter().collect();
        missing.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
        let calls: usize = groups.iter().map(|g| g.calls.len()).sum();
        println!("scriptlet rules carried: {rules}; groups: {}; calls: {calls}", groups.len());
        println!("missing: {:?}", &missing[..missing.len().min(20)]);
        let yt: Vec<_> = groups.iter().filter(|g| g.allow.iter().any(|a| a.contains("youtube"))).collect();
        for g in yt {
            println!("youtube group {:?}: {:?}", g.allow, g.calls.iter().map(|c| &c.0).collect::<Vec<_>>());
        }
    }
}
