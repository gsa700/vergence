//! Protection's element hiding for named sites (`site.example##.ad`) as
//! style sheets, one per site, rather than WebKit's content rules.
//!
//! WebKit holds such a rule as an address filter that matches every
//! address, with the sites as a condition, and so weighs each of them for
//! every request a page makes: EasyList alone has some 13,000, and with
//! them a busy page spent most of its time in the matcher. As style sheets
//! (WebKit user style sheets, each for its site's pages and frames) a page
//! carries only its own site's, and requests cost nothing more.
//!
//! What applies is what the content rules did: a rule's `#@#` exceptions
//! keep it off their sites (everywhere, when they name none), a `~site`
//! keeps it off that site, and `$elemhide` or `$document` page exceptions
//! keep every sheet off theirs. A selector that could end its rule
//! ([`fits`] says) stays a content rule.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::parse::{List, PageKind};

/// The hiding for one site.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Style {
    /// The site, with everything under it.
    pub site: String,
    /// Sites under it (or above it) where it does not apply.
    pub block: Vec<String>,
    pub selectors: Vec<String>,
}

/// Whether a selector can be written into a style sheet as it is: nothing
/// that ends a rule or a sheet, opens a comment or an at-rule, or a string
/// left open.
pub fn fits(selector: &str) -> bool {
    !selector.is_empty()
        && !selector.contains(['{', '}', ';', '@', '<', '\\', '\n', '\r'])
        && !selector.contains("/*")
        && !selector.contains("*/")
        && selector.matches('"').count().is_multiple_of(2)
        && selector.matches('\'').count().is_multiple_of(2)
}

/// Whether `a` is `b` or under it.
fn under(a: &str, b: &str) -> bool {
    a == b || (a.len() > b.len() && a.ends_with(b) && a.as_bytes()[a.len() - b.len() - 1] == b'.')
}

/// The lists' element hiding for named sites, by site, sorted.
pub fn styles(lists: &[&List]) -> Vec<Style> {
    let cosmetic = || lists.iter().flat_map(|l| l.cosmetic.iter());
    // `#@#` exceptions by selector: everywhere, or the sites they name.
    let mut except: HashMap<&str, (bool, BTreeSet<&str>)> = HashMap::new();
    for c in cosmetic().filter(|c| c.exception) {
        let e = except.entry(c.selector.as_str()).or_default();
        if c.domains.include.is_empty() {
            e.0 = true;
        }
        e.1.extend(c.domains.include.iter().map(String::as_str));
    }
    let page_off: Vec<&str> = lists
        .iter()
        .flat_map(|l| l.page.iter())
        .filter(|p| matches!(p.kind, PageKind::ElemHide | PageKind::Document))
        .map(|p| p.host.as_str())
        .collect();
    let mut by: BTreeMap<(String, Vec<String>), BTreeSet<String>> = BTreeMap::new();
    for c in cosmetic().filter(|c| !c.exception && !c.domains.include.is_empty() && fits(&c.selector)) {
        let none = BTreeSet::new();
        let (everywhere, sites) = except.get(c.selector.as_str()).map_or((false, &none), |(e, s)| (*e, s));
        if everywhere {
            continue;
        }
        for site in &c.domains.include {
            // Turned off for the whole site (or above it): not for it at all.
            if sites.iter().any(|s| under(site, s)) {
                continue;
            }
            let mut block: Vec<String> = c
                .domains
                .exclude
                .iter()
                .map(String::as_str)
                .chain(sites.iter().copied())
                .filter(|b| under(b, site))
                .map(String::from)
                .collect();
            block.sort();
            block.dedup();
            by.entry((site.clone(), block)).or_default().insert(c.selector.clone());
        }
    }
    by.into_iter()
        .map(|((site, mut block), selectors)| {
            block.extend(page_off.iter().filter(|p| under(p, &site) || under(&site, p)).map(|p| p.to_string()));
            block.sort();
            block.dedup();
            Style { site, block, selectors: selectors.into_iter().collect() }
        })
        .collect()
}

impl Style {
    /// The sheet: each selector a rule of its own (one WebKit cannot read
    /// loses only itself).
    pub fn sheet(&self) -> String {
        let mut out = String::new();
        for s in &self.selectors {
            out.push_str(s);
            out.push_str("{display:none!important}\n");
        }
        out
    }
}

/// Styles kept as text: a line per style (`S`, site, blocked sites), then
/// its selectors (`.`, the selector).
pub fn to_text(styles: &[Style]) -> String {
    let mut out = String::new();
    for s in styles {
        out.push_str(&format!("S\t{}\t{}\n", s.site, s.block.join(",")));
        for sel in &s.selectors {
            out.push_str(".\t");
            out.push_str(sel);
            out.push('\n');
        }
    }
    out
}

/// Styles read back from [`to_text`] (what it cannot read is skipped).
pub fn from_text(text: &str) -> Vec<Style> {
    let mut out: Vec<Style> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("S\t") {
            let (site, block) = rest.split_once('\t').unwrap_or((rest, ""));
            let block = block.split(',').filter(|b| !b.is_empty()).map(String::from).collect();
            out.push(Style { site: site.to_string(), block, selectors: Vec::new() });
        } else if let (Some(sel), Some(s)) = (line.strip_prefix(".\t"), out.last_mut())
            && fits(sel)
        {
            s.selectors.push(sel.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn of(text: &str) -> Vec<Style> {
        styles(&[&parse(text)])
    }

    #[test]
    fn hiding_for_sites_is_grouped_by_site() {
        let s = of("a.example,b.example##.ad\na.example###banner\n##.everywhere\n");
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].site, "a.example");
        assert_eq!(s[0].selectors, ["#banner", ".ad"]);
        assert_eq!(s[1].site, "b.example");
        assert_eq!(s[1].sheet(), ".ad{display:none!important}\n");
    }

    #[test]
    fn exceptions_and_excluded_sites_are_kept_off() {
        let s = of("a.example,~shop.a.example##.ad\nb.example##.ad\nc.example##.x\n\
                    sub.b.example#@#.ad\nc.example#@#.x\n##.gone\nd.example##.gone\n#@#.gone\n");
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].site.as_str(), s[0].block.as_slice()), ("a.example", &["shop.a.example".to_string()][..]));
        assert_eq!((s[1].site.as_str(), s[1].block.as_slice()), ("b.example", &["sub.b.example".to_string()][..]));
    }

    #[test]
    fn page_exceptions_keep_every_sheet_off_their_sites() {
        let s = of("a.example##.ad\n@@||news.a.example^$elemhide\n@@||b.example^$document\nx.b.example##.y\n");
        assert_eq!(s[0].block, ["news.a.example"]);
        assert_eq!(s[1].block, ["b.example"]);
    }

    #[test]
    fn a_selector_that_could_end_its_rule_is_not_taken() {
        for bad in ["a{}", "a;b", "a/*", "@import", "a[x=\"]", "a\\b"] {
            assert!(!fits(bad), "{bad}");
        }
        for good in [".ad", "div[id^=\"ad-\"]", "a[href*='x'] > img", ".a:not(.b)"] {
            assert!(fits(good), "{good}");
        }
        assert!(of("a.example##a{}\n").is_empty());
    }

    #[test]
    fn styles_kept_as_text_come_back_the_same() {
        let s = of("a.example,~x.a.example##.ad\na.example##div[id^=\"ad\"]\nb.example##.z\n");
        assert_eq!(from_text(&to_text(&s)), s);
    }
}
