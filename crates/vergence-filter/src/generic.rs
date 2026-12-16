//! Protection's generic element hiding (`##.ad`, naming no site) by the
//! class and id names a page has, rather than WebKit's content rules.
//!
//! WebKit holds every generic rule in one style sheet weighed on every page,
//! again at each change to it: EasyList's ~14,000 made a page that changes
//! all the time (Speedometer's NewsSite) run at two thirds of its speed. As
//! uBlock does, a selector that begins with a class (`.ad-box`) or an id
//! (`#banner`) is kept under that name, and a page is given only the
//! selectors whose names it has, as its elements appear (scriptlets.rs
//! watches the names and adds the sheets). A selector that begins with
//! neither (`a[href^="…"]`, `div > .x`) or lists several (`.a, .b`) is
//! given to every page, as before.
//!
//! What applies is what the content rules did: a `#@#` exception keeps its
//! selector off its sites (everywhere, when it names none), a rule's `~site`
//! keeps it off that site, and `$generichide`, `$elemhide` and `$document`
//! page exceptions keep all of it off theirs.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::parse::{List, PageKind};
use crate::styles::fits;

/// The generic hiding, indexed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Generic {
    /// The selectors, each once.
    pub selectors: Vec<String>,
    /// Selector indices by the name they need (`.class` or `#id`).
    pub keys: BTreeMap<String, Vec<u32>>,
    /// Selectors every page is given.
    pub always: Vec<u32>,
    /// Sites a selector is kept off (with everything under them).
    pub except: BTreeMap<u32, Vec<String>>,
    /// Sites with no generic hiding at all.
    pub off: Vec<String>,
}

/// Whether `a` is `b` or under it.
pub fn under(a: &str, b: &str) -> bool {
    a == b || (a.len() > b.len() && a.ends_with(b) && a.as_bytes()[a.len() - b.len() - 1] == b'.')
}

/// The name a selector needs, when it begins with a class or an id and lists
/// no other selector: `.ad-box > img` needs `.ad-box`.
pub fn key(selector: &str) -> Option<String> {
    let s = selector.trim();
    let first = s.chars().next()?;
    if (first != '.' && first != '#') || s.contains(',') {
        return None;
    }
    let name: String =
        s[1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || !c.is_ascii()).collect();
    (!name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit())).then(|| format!("{first}{name}"))
}

/// The lists' generic element hiding, indexed.
pub fn generic(lists: &[&List]) -> Generic {
    let cosmetic = || lists.iter().flat_map(|l| l.cosmetic.iter());
    let mut except: HashMap<&str, (bool, BTreeSet<&str>)> = HashMap::new();
    for c in cosmetic().filter(|c| c.exception) {
        let e = except.entry(c.selector.as_str()).or_default();
        if c.domains.include.is_empty() {
            e.0 = true;
        }
        e.1.extend(c.domains.include.iter().map(String::as_str));
    }
    let mut off: Vec<String> = lists
        .iter()
        .flat_map(|l| l.page.iter())
        .filter(|p| matches!(p.kind, PageKind::GenericHide | PageKind::ElemHide | PageKind::Document))
        .map(|p| p.host.clone())
        .collect();
    off.sort();
    off.dedup();
    // A selector once, its sites kept off gathered from each of its rules: a
    // site is off only where every rule for it is.
    let mut by: BTreeMap<&str, Option<BTreeSet<String>>> = BTreeMap::new();
    for c in cosmetic().filter(|c| !c.exception && c.domains.include.is_empty() && fits(&c.selector)) {
        let none = BTreeSet::new();
        let (everywhere, sites) = except.get(c.selector.as_str()).map_or((false, &none), |(e, s)| (*e, s));
        if everywhere {
            continue;
        }
        let mine: BTreeSet<String> =
            c.domains.exclude.iter().cloned().chain(sites.iter().map(|s| s.to_string())).collect();
        let e = by.entry(c.selector.as_str()).or_insert_with(|| Some(mine.clone()));
        if let Some(have) = e {
            *have = have.intersection(&mine).cloned().collect();
        }
    }
    let mut g = Generic { off, ..Default::default() };
    for (i, (selector, sites)) in by.into_iter().enumerate() {
        let i = i as u32;
        g.selectors.push(selector.to_string());
        match key(selector) {
            Some(k) => g.keys.entry(k).or_default().push(i),
            None => g.always.push(i),
        }
        if let Some(sites) = sites.filter(|s| !s.is_empty()) {
            g.except.insert(i, sites.into_iter().collect());
        }
    }
    g
}

impl Generic {
    pub fn is_empty(&self) -> bool {
        self.selectors.is_empty()
    }

    /// Whether `host` has no generic hiding.
    pub fn off_for(&self, host: &str) -> bool {
        self.off.iter().any(|o| under(host, o))
    }

    /// The selectors for `host` among `indices`: those not kept off it.
    pub fn for_host(&self, host: &str, indices: impl IntoIterator<Item = u32>) -> Vec<u32> {
        indices
            .into_iter()
            .filter(|i| !self.except.get(i).is_some_and(|sites| sites.iter().any(|s| under(host, s))))
            .collect()
    }

    /// A sheet of the selectors `indices` names: each a rule of its own (one
    /// WebKit cannot read loses only itself).
    pub fn sheet(&self, indices: &[u32]) -> String {
        let mut out = String::new();
        for &i in indices {
            if let Some(s) = self.selectors.get(i as usize) {
                out.push_str(s);
                out.push_str("{display:none!important}\n");
            }
        }
        out
    }
}

/// The index kept as text: `O\tsite` for each site with none, then a line
/// per selector: `G\t<sites kept off, comma between>\t<selector>`.
pub fn to_text(g: &Generic) -> String {
    let mut out = String::new();
    for o in &g.off {
        out.push_str(&format!("O\t{o}\n"));
    }
    for (i, s) in g.selectors.iter().enumerate() {
        let sites = g.except.get(&(i as u32)).map(|v| v.join(",")).unwrap_or_default();
        out.push_str(&format!("G\t{sites}\t{s}\n"));
    }
    out
}

/// The index read back from [`to_text`] (what it cannot read is skipped).
pub fn from_text(text: &str) -> Generic {
    let mut g = Generic::default();
    for line in text.lines() {
        if let Some(site) = line.strip_prefix("O\t") {
            g.off.push(site.to_string());
        } else if let Some(rest) = line.strip_prefix("G\t")
            && let Some((sites, selector)) = rest.split_once('\t')
            && fits(selector)
        {
            let i = g.selectors.len() as u32;
            g.selectors.push(selector.to_string());
            match key(selector) {
                Some(k) => g.keys.entry(k).or_default().push(i),
                None => g.always.push(i),
            }
            let sites: Vec<String> = sites.split(',').filter(|s| !s.is_empty()).map(String::from).collect();
            if !sites.is_empty() {
                g.except.insert(i, sites);
            }
        }
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn of(text: &str) -> Generic {
        generic(&[&parse(text)])
    }

    #[test]
    fn a_selector_is_kept_under_the_class_or_id_it_begins_with() {
        assert_eq!(key(".ad-box > img").as_deref(), Some(".ad-box"));
        assert_eq!(key("#banner_top").as_deref(), Some("#banner_top"));
        assert_eq!(key(".ad:not(.x)").as_deref(), Some(".ad"));
        assert_eq!(key("div.ad"), None);
        assert_eq!(key("a[href^=\"http://ads.\"]"), None);
        assert_eq!(key(".a, .b"), None);
        assert_eq!(key("#1x"), None);
        assert_eq!(key("."), None);
    }

    #[test]
    fn generic_rules_are_indexed_and_site_rules_left_to_styles() {
        let g = of("##.ad-box\n###banner\n##a[href^=\"x\"]\nsite.example##.only-there\n##.ad-box\n");
        assert_eq!(g.selectors.len(), 3);
        assert_eq!(g.keys[".ad-box"].len(), 1);
        assert_eq!(g.keys["#banner"].len(), 1);
        assert_eq!(g.always.len(), 1);
        assert_eq!(g.sheet(&g.always), "a[href^=\"x\"]{display:none!important}\n");
    }

    #[test]
    fn exceptions_and_page_exceptions_keep_it_off() {
        let g = of("##.ad\n~shop.example##.promo\nnews.example#@#.ad\n##.gone\n#@#.gone\n\
                    @@||quiet.example^$generichide\n@@||calm.example^$elemhide\n");
        assert!(!g.selectors.iter().any(|s| s == ".gone"));
        let ad = g.keys[".ad"][0];
        let promo = g.keys[".promo"][0];
        assert_eq!(g.for_host("www.news.example", [ad, promo]), [promo]);
        assert_eq!(g.for_host("shop.example", [ad, promo]), [ad]);
        assert_eq!(g.for_host("other.example", [ad, promo]), [ad, promo]);
        assert!(g.off_for("a.quiet.example") && g.off_for("calm.example") && !g.off_for("example"));
    }

    #[test]
    fn a_site_is_off_only_where_every_rule_for_the_selector_is() {
        let g = of("~a.example##.ad\n##.ad\n");
        let ad = g.keys[".ad"][0];
        assert_eq!(g.for_host("a.example", [ad]), [ad]);
    }

    #[test]
    fn a_selector_that_could_end_its_rule_is_not_taken() {
        assert!(of("##a{}\n").is_empty());
    }

    #[test]
    fn the_index_kept_as_text_comes_back_the_same() {
        let g = of("##.ad\n~x.example##.promo\n##div[id^=\"ad\"]\n@@||q.example^$generichide\ny.example#@#.ad\n");
        assert_eq!(from_text(&to_text(&g)), g);
    }
}
