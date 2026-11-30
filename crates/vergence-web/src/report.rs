//! What Protection blocked, by day and by site, for the start page's Privacy
//! Report ("412 ads and trackers blocked this week"). The site is the one
//! whose page the load was blocked on, not the tracker's: the report tells
//! the person where they were followed.
//!
//! Kept on this computer only, in a small text file beside the lists, for
//! [`DAYS`] days: older days are dropped as they pass. A site's counts go
//! when its data is forgotten, so the report never remembers a visit the
//! person asked to forget.

use std::collections::BTreeMap;
use std::path::Path;

/// How many days are kept and reported (today among them).
pub const DAYS: u32 = 7;

/// The most sites kept for one day: past it, a day's further sites are
/// counted in its total only (a page that loads from thousands of hosts
/// cannot grow the file without bound).
pub const MAX_SITES_A_DAY: usize = 500;

/// The name the counts beyond [`MAX_SITES_A_DAY`] are kept under.
const OTHER: &str = "-";

/// Days since 1970 (UTC), for `secs` seconds since 1970.
pub fn day_of(secs: u64) -> u32 {
    (secs / 86_400) as u32
}

/// Today, as [`day_of`] counts.
pub fn today() -> u32 {
    day_of(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

/// The counts: day, then site, then how many loads were blocked.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    days: BTreeMap<u32, BTreeMap<String, u32>>,
}

impl Report {
    /// `n` loads blocked on `day` on a page of `site` (empty: a page of no
    /// site, counted as other).
    pub fn add(&mut self, day: u32, site: &str, n: u32) {
        let sites = self.days.entry(day).or_default();
        let site = if site.is_empty() || site == OTHER { OTHER } else { site };
        let key = if sites.contains_key(site) || sites.len() < MAX_SITES_A_DAY { site } else { OTHER };
        let c = sites.entry(key.to_string()).or_insert(0);
        *c = c.saturating_add(n);
    }

    /// Drops the days older than the last [`DAYS`] before `today`; true if
    /// any went.
    pub fn prune(&mut self, today: u32) -> bool {
        let first = today.saturating_sub(DAYS - 1);
        let before = self.days.len();
        self.days.retain(|d, _| *d >= first && *d <= today);
        self.days.len() != before
    }

    /// Forgets `site` and the sites under it (`news.example` takes
    /// `www.news.example` too); true if any were kept.
    pub fn forget(&mut self, site: &str) -> bool {
        let under = format!(".{site}");
        let mut any = false;
        for sites in self.days.values_mut() {
            sites.retain(|s, _| {
                let gone = s == site || s.ends_with(&under);
                any |= gone;
                !gone
            });
        }
        self.days.retain(|_, s| !s.is_empty());
        any
    }

    /// The last [`DAYS`] days up to `today`: the total, and each site's
    /// count, most first (sites past the day's limit not named).
    pub fn summary(&self, today: u32) -> (u32, Vec<(String, u32)>) {
        let first = today.saturating_sub(DAYS - 1);
        let mut by_site: BTreeMap<&str, u32> = BTreeMap::new();
        let mut total = 0u32;
        for (_, sites) in self.days.range(first..=today) {
            for (site, n) in sites {
                total = total.saturating_add(*n);
                if site != OTHER {
                    let c = by_site.entry(site).or_insert(0);
                    *c = c.saturating_add(*n);
                }
            }
        }
        let mut sites: Vec<(String, u32)> = by_site.into_iter().map(|(s, n)| (s.to_string(), n)).collect();
        sites.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        (total, sites)
    }

    /// As the file keeps it: "<day> <count> <site>", a line each.
    pub fn text(&self) -> String {
        let mut t = String::new();
        for (day, sites) in &self.days {
            for (site, n) in sites {
                t.push_str(&format!("{day} {n} {site}\n"));
            }
        }
        t
    }

    /// Read from the file's text; lines that make no sense are skipped.
    pub fn parse(text: &str) -> Report {
        let mut r = Report::default();
        for line in text.lines() {
            let mut f = line.splitn(3, ' ');
            let (Some(day), Some(n), Some(site)) = (f.next(), f.next(), f.next()) else { continue };
            let (Ok(day), Ok(n)) = (day.parse::<u32>(), n.parse::<u32>()) else { continue };
            let site = site.trim();
            if site.is_empty() || site.contains(char::is_whitespace) {
                continue;
            }
            r.add(day, site, n);
        }
        r
    }

    /// Read from `path` (none there: empty).
    pub fn load(path: &Path) -> Report {
        std::fs::read_to_string(path).map(|t| Report::parse(&t)).unwrap_or_default()
    }

    /// Written to `path`, owner-only (it says where the person has been).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("new");
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(self.text().as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_by_site_most_first() {
        let mut r = Report::default();
        r.add(100, "news.example", 3);
        r.add(100, "a.example", 5);
        r.add(101, "news.example", 4);
        assert_eq!(r.summary(101), (12, vec![("news.example".into(), 7), ("a.example".into(), 5)]));
    }

    #[test]
    fn only_the_last_seven_days() {
        let mut r = Report::default();
        r.add(93, "old.example", 10);
        r.add(94, "a.example", 1);
        r.add(100, "a.example", 2);
        assert_eq!(r.summary(100), (3, vec![("a.example".into(), 3)]));
        assert!(r.prune(100));
        assert!(!r.text().contains("old.example"));
        assert!(!r.prune(100));
    }

    #[test]
    fn a_forgotten_site_goes_with_what_is_under_it() {
        let mut r = Report::default();
        r.add(100, "news.example", 3);
        r.add(100, "www.news.example", 1);
        r.add(100, "othernews.example", 2);
        assert!(r.forget("news.example"));
        assert_eq!(r.summary(100), (2, vec![("othernews.example".into(), 2)]));
        assert!(!r.forget("news.example"));
    }

    #[test]
    fn too_many_sites_counted_as_other() {
        let mut r = Report::default();
        for i in 0..MAX_SITES_A_DAY + 10 {
            r.add(100, &format!("s{i}.example"), 1);
        }
        let (total, sites) = r.summary(100);
        assert_eq!(total, (MAX_SITES_A_DAY + 10) as u32);
        assert_eq!(sites.len(), MAX_SITES_A_DAY);
    }

    #[test]
    fn kept_as_text_and_read_back() {
        let mut r = Report::default();
        r.add(100, "news.example", 3);
        r.add(101, "", 2);
        let back = Report::parse(&(r.text() + "nonsense\n100 x y\n100 5 two words\n"));
        assert_eq!(back, r);
    }

    #[test]
    fn days_from_seconds() {
        assert_eq!(day_of(0), 0);
        assert_eq!(day_of(86_399), 0);
        assert_eq!(day_of(86_400), 1);
    }
}
