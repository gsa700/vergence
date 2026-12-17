//! Parsed lists into WebKit's content blockers (its content-extension JSON).
//!
//! WebKit runs a list's rules in order, each rule's action applying to what
//! its trigger matches; `ignore-previous-rules` undoes every action of the
//! rules before it that matched the same load. So the order is the design:
//!
//! 1. Blocks. A block naming no type has no `resource-type` (one rule, not
//!    one per type), so it matches the page itself too, until step 3.
//! 2. Network exceptions, typed so that they never match the page's own
//!    load (or they would undo its element hiding, which comes later).
//! 3. The page itself let through: blocks are for what a page loads, not
//!    the page (both filter syntaxes mean that).
//! 4. Blocks of the page itself (`$document`): a site blocked outright.
//! 5. Element hiding naming no site, less the sites its `#@#` exceptions
//!    name.
//! 6. `$generichide` sites: step 5 undone there.
//! 7. Element hiding for named sites.
//! 8. `$elemhide` sites: steps 5 and 7 undone there.
//! 9. `$document` exceptions: the site let be entirely.
//! 10. `$important` blocks, which no exception undoes.
//!
//! Site conditions (`if-domain`, `unless-domain`) are the page's site, as
//! the filters' `domain=` means. WebKit refuses a trigger with both, and a
//! list mixing them with page-address conditions; this compiler writes
//! only site conditions.
//!
//! Over `max_rules`, the blocks of step 1 are split across several lists,
//! and every list after the first repeats steps 2, 3 and 9, so an exception
//! still reaches every block. The same lists give the same output, byte for
//! byte, so an unchanged list need not be compiled again.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::json;
use crate::parse::{Cosmetic, Domains, List, Network, PageKind, Party, Pattern, Types};
use crate::pattern;

/// WebKit's content blockers for some lists.
#[derive(Debug, Clone, Default)]
pub struct Compiled {
    /// Each a JSON rule list for one WebKit content filter.
    pub filters: Vec<String>,
    /// Rules written, over all the filters (repeated exceptions counted once).
    pub rules: usize,
    /// Filters the lists carried that WebKit cannot (a regex outside its
    /// subset, a non-ASCII address), by why.
    pub not_carried: BTreeMap<&'static str, u32>,
}

/// WebKit's own limit is its memory; Safari's is 150,000 rules a list,
/// which keeps a list's compile time and size in reason.
pub const MAX_RULES: usize = 150_000;

#[derive(Default)]
struct Sections {
    s: [Vec<String>; 10],
    seen: HashSet<String>,
}

impl Sections {
    fn push(&mut self, step: usize, rule: String) {
        if self.seen.insert(rule.clone()) {
            self.s[step - 1].push(rule);
        }
    }
}

/// A trigger, written with its keys in one order.
#[derive(Clone, Default)]
struct Trigger {
    url: String,
    case: bool,
    types: Vec<&'static str>,
    party: Option<Party>,
    context: Option<&'static str>,
    if_domain: Vec<String>,
    unless_domain: Vec<String>,
}

impl Trigger {
    fn json(&self) -> String {
        let mut t = format!("\"url-filter\":{}", json::string(&self.url));
        if self.case {
            t.push_str(",\"url-filter-is-case-sensitive\":true");
        }
        if !self.types.is_empty() {
            t.push_str(&format!(",\"resource-type\":{}", json::array(self.types.iter().copied())));
        }
        match self.party {
            Some(Party::First) => t.push_str(",\"load-type\":[\"first-party\"]"),
            Some(Party::Third) => t.push_str(",\"load-type\":[\"third-party\"]"),
            None => {}
        }
        if let Some(c) = self.context {
            t.push_str(&format!(",\"load-context\":[{}]", json::string(c)));
        }
        let sites = |d: &[String]| {
            json::array(d.iter().map(|s| format!("*{s}")).collect::<Vec<_>>().iter().map(String::as_str))
        };
        if !self.if_domain.is_empty() {
            t.push_str(&format!(",\"if-domain\":{}", sites(&self.if_domain)));
        } else if !self.unless_domain.is_empty() {
            t.push_str(&format!(",\"unless-domain\":{}", sites(&self.unless_domain)));
        }
        t
    }
}

fn rule(t: &Trigger, action: &str) -> String {
    format!("{{\"trigger\":{{{}}},\"action\":{{{action}}}}}", t.json())
}

const BLOCK: &str = "\"type\":\"block\"";
const IGNORE: &str = "\"type\":\"ignore-previous-rules\"";

/// A type set as WebKit's resource types: each part with the load context
/// it needs (a page in a frame and the page itself are both "document").
fn webkit_types(t: Types) -> Vec<(Vec<&'static str>, Option<&'static str>)> {
    let mut base = Vec::new();
    for (bit, names) in [
        (Types::IMAGE, &["image", "svg-document"][..]),
        (Types::STYLESHEET, &["style-sheet"]),
        (Types::SCRIPT, &["script"]),
        (Types::FONT, &["font"]),
        (Types::MEDIA, &["media"]),
        (Types::XHR, &["fetch"]),
        (Types::WEBSOCKET, &["websocket"]),
        (Types::PING, &["ping"]),
        (Types::POPUP, &["popup"]),
        (Types::OTHER, &["other"]),
    ] {
        if t.has(bit) {
            base.extend_from_slice(names);
        }
    }
    let mut out = Vec::new();
    match (t.has(Types::DOCUMENT), t.has(Types::SUBDOCUMENT)) {
        (true, true) => base.push("document"),
        (false, true) => out.push((vec!["document"], Some("child-frame"))),
        (true, false) => out.push((vec!["document"], Some("top-frame"))),
        (false, false) => {}
    }
    if !base.is_empty() {
        out.insert(0, (base, None));
    }
    out
}

/// Compiles lists into WebKit's content blockers, at most `max_rules` a
/// filter ([`MAX_RULES`] is the usual).
pub fn compile(lists: &[&List], max_rules: usize) -> Compiled {
    compile_except(lists, max_rules, &HashSet::new(), false)
}

/// [`compile`], less the filters (by their text) that `taken` names: those
/// the address table holds ([`crate::table`]); and with `site_styles`, less
/// the element hiding that style sheets carry: for named sites
/// ([`crate::styles`]) and generic, by the names a page has
/// ([`crate::generic`]).
pub fn compile_except(lists: &[&List], max_rules: usize, taken: &HashSet<String>, site_styles: bool) -> Compiled {
    compile_narrowed(lists, max_rules, taken, &HashSet::new(), site_styles)
}

/// [`compile_except`], with the blocks `narrowed` names (by their text) kept
/// to WebSocket requests: the rest of what they block is judged elsewhere
/// (crate::rules), and WebKit's rule would block it whatever the exceptions
/// judged there say.
pub fn compile_narrowed(
    lists: &[&List],
    max_rules: usize,
    taken: &HashSet<String>,
    narrowed: &HashSet<String>,
    site_styles: bool,
) -> Compiled {
    let mut out = Compiled::default();
    let mut s = Sections::default();
    let bad: HashSet<&str> = lists.iter().flat_map(|l| l.badfilters.iter().map(String::as_str)).collect();

    for n in lists.iter().flat_map(|l| l.network.iter()) {
        if bad.contains(n.text.as_str()) || taken.contains(&n.text) {
            continue;
        }
        let kept;
        let n = if narrowed.contains(&n.text) {
            kept = Network { types: Some(Types::WEBSOCKET), ..n.clone() };
            &kept
        } else {
            n
        };
        if let Err(why) = network(&mut s, n) {
            *out.not_carried.entry(why).or_default() += 1;
        }
    }
    s.push(
        3,
        rule(
            &Trigger { url: ".*".into(), types: vec!["document"], context: Some("top-frame"), ..Default::default() },
            IGNORE,
        ),
    );
    cosmetics(&mut s, lists.iter().flat_map(|l| l.cosmetic.iter()), site_styles);
    let mut pages: Vec<_> = lists.iter().flat_map(|l| l.page.iter()).collect();
    pages.sort_by(|a, b| (a.kind, &a.host).cmp(&(b.kind, &b.host)));
    for p in pages {
        let (step, types) = match p.kind {
            PageKind::GenericHide => (6, vec!["document"]),
            PageKind::ElemHide => (8, vec!["document"]),
            PageKind::Document => (9, vec![]),
        };
        let t = Trigger { url: ".*".into(), types, if_domain: vec![p.host.clone()], ..Default::default() };
        s.push(step, rule(&t, IGNORE));
    }

    let [blocks, exceptions, page_through, rest @ ..] = s.s;
    let repeated: Vec<String> = exceptions.iter().chain(&page_through).chain(&rest[5]).cloned().collect();
    let first_rest: Vec<String> =
        exceptions.iter().chain(&page_through).chain(rest.iter().flatten()).cloned().collect();
    out.rules = blocks.len() + first_rest.len();
    let max = max_rules.max(repeated.len() + 1);
    let room_first = max.saturating_sub(first_rest.len()).max(1);
    let room_more = max - repeated.len();
    let (head, mut tail) = blocks.split_at(blocks.len().min(room_first));
    out.filters.push(write(head.iter().chain(&first_rest)));
    while !tail.is_empty() {
        let (part, more) = tail.split_at(tail.len().min(room_more));
        out.filters.push(write(part.iter().chain(&repeated)));
        tail = more;
    }
    out
}

fn write<'a>(rules: impl Iterator<Item = &'a String>) -> String {
    let rules: Vec<&str> = rules.map(String::as_str).collect();
    format!("[\n{}\n]\n", rules.join(",\n"))
}

fn network(s: &mut Sections, n: &Network) -> Result<(), &'static str> {
    let url = match &n.pattern {
        Pattern::Plain(p) => pattern::plain(p)?,
        Pattern::Regex(r) => pattern::regex(r)?,
    };
    let base = Trigger {
        url,
        case: n.match_case,
        party: n.party,
        if_domain: n.domains.include.clone(),
        unless_domain: if n.domains.include.is_empty() { n.domains.exclude.clone() } else { Vec::new() },
        ..Default::default()
    };
    // A block naming no type: one rule, with no types (see step 3).
    if !n.exception && !n.important && n.types.is_none() {
        s.push(1, rule(&base, BLOCK));
        mixed_sites(s, 2, &base, &n.domains, &[], None);
        return Ok(());
    }
    let types = n.types.unwrap_or(Types::DEFAULT);
    for (names, context) in webkit_types(types) {
        let t = Trigger { types: names.clone(), context, ..base.clone() };
        if n.exception {
            s.push(2, rule(&t, IGNORE));
        } else {
            let step = if n.important {
                10
            } else if context == Some("top-frame") {
                4
            } else {
                1
            };
            s.push(step, rule(&t, BLOCK));
            // The excluded sites' exception right after, in the same step (an
            // `$important` block's too: it is the last step, nothing after it).
            mixed_sites(s, step.max(2), &base, &n.domains, &names, context);
        }
    }
    Ok(())
}

/// A block limited to some sites but not some of theirs (`domain=a.com|
/// ~b.a.com`): WebKit's trigger takes one or the other, so the block is
/// for the sites and an exception for the excluded ones follows it.
fn mixed_sites(
    s: &mut Sections,
    step: usize,
    base: &Trigger,
    d: &Domains,
    types: &[&'static str],
    context: Option<&'static str>,
) {
    if d.include.is_empty() || d.exclude.is_empty() {
        return;
    }
    let t = Trigger {
        types: types.to_vec(),
        context,
        if_domain: d.exclude.clone(),
        unless_domain: Vec::new(),
        ..base.clone()
    };
    s.push(step, rule(&t, IGNORE));
}

fn hide(selector: &str) -> String {
    format!("\"type\":\"css-display-none\",\"selector\":{}", json::string(selector))
}

fn cosmetics<'a>(s: &mut Sections, all: impl Iterator<Item = &'a Cosmetic>, site_styles: bool) {
    let all: Vec<&Cosmetic> = all.collect();
    // `#@#` exceptions by selector: the sites they name, or all sites.
    let mut except: HashMap<&str, (bool, BTreeSet<&str>)> = HashMap::new();
    for c in all.iter().filter(|c| c.exception) {
        let e = except.entry(c.selector.as_str()).or_default();
        if c.domains.include.is_empty() {
            e.0 = true;
        }
        e.1.extend(c.domains.include.iter().map(String::as_str));
    }
    for c in all.iter().filter(|c| !c.exception) {
        // Looked at, not copied: a selector's exceptions may name many sites,
        // and copying them for each of its rules made a crafted list's work grow
        // with the square of its size.
        let none = BTreeSet::new();
        let (everywhere, sites) = except.get(c.selector.as_str()).map_or((false, &none), |(e, s)| (*e, s));
        if everywhere {
            continue;
        }
        if c.domains.include.is_empty() {
            if site_styles && crate::styles::fits(&c.selector) {
                continue;
            }
            let mut unless: BTreeSet<&str> = c.domains.exclude.iter().map(String::as_str).collect();
            unless.extend(sites.iter().copied());
            let t = Trigger {
                url: ".*".into(),
                unless_domain: unless.into_iter().map(String::from).collect(),
                ..Default::default()
            };
            s.push(5, rule(&t, &hide(&c.selector)));
        } else if site_styles && crate::styles::fits(&c.selector) {
            continue;
        } else {
            let include: Vec<String> =
                c.domains.include.iter().filter(|d| !sites.contains(d.as_str())).cloned().collect();
            if include.is_empty() {
                continue;
            }
            let t = Trigger { url: ".*".into(), if_domain: include, ..Default::default() };
            s.push(7, rule(&t, &hide(&c.selector)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn rules(text: &str) -> Vec<String> {
        let l = parse(text);
        let c = compile(&[&l], MAX_RULES);
        assert_eq!(c.filters.len(), 1);
        c.filters[0]
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim()
            .split(",\n")
            .map(String::from)
            .collect()
    }

    #[test]
    fn a_plain_block_and_the_page_let_through() {
        let r = rules("||ads.example^");
        assert_eq!(r.len(), 2);
        assert!(r[0].contains(r#""action":{"type":"block"}"#));
        assert!(!r[0].contains("resource-type"));
        assert_eq!(
            r[1],
            r#"{"trigger":{"url-filter":".*","resource-type":["document"],"load-context":["top-frame"]},"action":{"type":"ignore-previous-rules"}}"#
        );
    }

    #[test]
    fn the_steps_in_order() {
        let text = "@@||x.example^$document\n||imp.example^$important\nexample.org##.local\n##.ad\n\
                    @@||cdn.example^$script\n||site.example^$document\n@@||news.example^$generichide\n\
                    ||ads.example^\n@@||shop.example^$elemhide";
        let r = rules(text);
        let at = |needle: &str| r.iter().position(|x| x.contains(needle)).unwrap_or_else(|| panic!("{needle}"));
        let block = at("ads\\\\.example");
        let exception = at("cdn\\\\.example");
        let page = at(r#""load-context":["top-frame"]},"action":{"type":"ignore"#);
        let site_block = at("site\\\\.example");
        let generic = at(r#""selector":".ad""#);
        let generichide = at("*news.example");
        let local = at(r#""selector":".local""#);
        let elemhide = at("*shop.example");
        let document = at("*x.example");
        let important = at("imp\\\\.example");
        let order = [block, exception, page, site_block, generic, generichide, local, elemhide, document, important];
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}\n{r:#?}");
    }

    #[test]
    fn an_important_block_spares_its_excluded_sites() {
        let r = rules("||imp.example^$important,domain=a.com|~b.a.com");
        let block = r.iter().position(|x| x.contains("imp\\\\.example") && x.contains(r#""type":"block""#)).unwrap();
        let spare = r.iter().position(|x| x.contains("imp\\\\.example") && x.contains("*b.a.com")).unwrap();
        assert!(r[spare].contains("ignore-previous-rules"));
        assert!(spare > block, "the exception follows the block it narrows");
    }

    #[test]
    fn types_and_frames() {
        let r = rules("||a.example^$script,image,third-party\n||b.example^$subdocument");
        assert!(r[0].contains(r#""resource-type":["image","svg-document","script"],"load-type":["third-party"]"#));
        assert!(r[1].contains(r#""resource-type":["document"],"load-context":["child-frame"]"#));
    }

    #[test]
    fn exceptions_never_match_the_page_itself() {
        let r = rules("@@||a.example/x");
        let mine: Vec<_> = r.iter().filter(|x| x.contains("a\\\\.example")).collect();
        assert_eq!(mine.len(), 2);
        assert!(mine[0].contains(r#""resource-type":["image","svg-document","style-sheet","script""#));
        assert!(!mine[0].contains(r#""document""#));
        assert!(mine[1].contains(r#""load-context":["child-frame"]"#));
    }

    #[test]
    fn sites_and_their_exceptions() {
        let r = rules(
            "||a.example^$domain=x.com|~sub.x.com\n##.ad\nfoo.com#@#.ad\nbar.com,baz.com##.local\nbar.com#@#.local",
        );
        assert!(r[0].contains(r#""if-domain":["*x.com"]"#));
        assert!(
            r.iter().any(|x| x.contains(r#""if-domain":["*sub.x.com"]},"action":{"type":"ignore-previous-rules"}"#))
        );
        assert!(r.iter().any(|x| {
            x.contains(r#""unless-domain":["*foo.com"]},"action":{"type":"css-display-none","selector":".ad"}"#)
        }));
        assert!(r.iter().any(|x| {
            x.contains(r#""if-domain":["*baz.com"]},"action":{"type":"css-display-none","selector":".local"}"#)
        }));
        let r = rules("##.gone\n#@#.gone");
        assert!(!r.iter().any(|x| x.contains(".gone")));
    }

    #[test]
    fn badfilter_cancels_across_lists() {
        let a = parse("||ads.example^$script\n||keep.example^");
        let b = parse("||ads.example^$script,badfilter");
        let c = compile(&[&a, &b], MAX_RULES);
        assert!(!c.filters[0].contains("ads"));
        assert!(c.filters[0].contains("keep"));
    }

    #[test]
    fn duplicates_merged_and_output_fixed() {
        let a = parse("||a.example^\n||a.example^\n##.x\n##.x");
        let one = compile(&[&a], MAX_RULES);
        assert_eq!(one.rules, 3);
        assert_eq!(compile(&[&a], MAX_RULES).filters, one.filters);
    }

    #[test]
    fn split_lists_repeat_the_exceptions() {
        let mut text = String::from("@@||ok.example^$script\n@@||let.example^$document\n##.ad\n");
        for i in 0..50 {
            text.push_str(&format!("||ads{i}.example^\n"));
        }
        let l = parse(&text);
        let c = compile(&[&l], 20);
        assert!(c.filters.len() > 2);
        for f in &c.filters {
            assert!(f.contains("ok\\\\.example"), "every filter has the exception");
            assert!(f.contains("*let.example"), "and the page exception");
            assert!(f.matches("\"trigger\"").count() <= 20);
        }
        assert_eq!(c.filters.iter().filter(|f| f.contains(".ad")).count(), 1, "element hiding once");
        let blocks: usize = c.filters.iter().map(|f| f.matches(r#""action":{"type":"block"}"#).count()).sum();
        assert_eq!(blocks, 50);
    }

    #[test]
    fn what_webkit_cannot_compile_is_counted() {
        let l = parse("/a|b/\n||ok.example^");
        let c = compile(&[&l], MAX_RULES);
        assert_eq!(c.not_carried["regex WebKit cannot compile"], 1);
    }

    /// The real lists, when a copy is at hand (VERGENCE_FILTER_LISTS, a
    /// folder of .txt lists): every line read, the output well formed.
    #[test]
    fn the_real_lists() {
        let Some(dir) = std::env::var_os("VERGENCE_FILTER_LISTS") else { return };
        let mut lists = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "txt") {
                let text = std::fs::read_to_string(e.path()).unwrap();
                let l = parse(&text);
                eprintln!(
                    "{}: {} filters, {} carried, not carried {:?}",
                    e.path().display(),
                    l.filters,
                    l.carried(),
                    l.not_carried
                );
                lists.push(l);
            }
        }
        let refs: Vec<&List> = lists.iter().collect();
        let t = std::time::Instant::now();
        let c = compile(&refs, MAX_RULES);
        eprintln!(
            "compiled: {} rules in {} filters in {:?}; not carried {:?}",
            c.rules,
            c.filters.len(),
            t.elapsed(),
            c.not_carried
        );
        for (i, f) in c.filters.iter().enumerate() {
            assert!(f.starts_with("[\n{") && f.ends_with("}\n]\n"));
            if let Some(out) = std::env::var_os("VERGENCE_FILTER_OUT") {
                std::fs::write(std::path::Path::new(&out).join(format!("protection-{i}.json")), f).unwrap();
            }
        }
    }

    #[test]
    fn generic_hiding_leaves_the_content_rules_when_sheets_carry_it() {
        let lists = [&parse("##.ad\n##a{}\nsite.example##.x\n")];
        let with = compile_except(&lists, MAX_RULES, &HashSet::new(), true).filters.join("\n");
        let without = compile_except(&lists, MAX_RULES, &HashSet::new(), false).filters.join("\n");
        assert!(!with.contains(r#""selector":".ad""#) && !with.contains(r#""selector":".x""#));
        assert!(without.contains(r#""selector":".ad""#) && without.contains(r#""selector":".x""#));
    }
}
