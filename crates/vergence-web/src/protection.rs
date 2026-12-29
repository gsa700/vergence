//! Protection's lists and settings (Protection milestone 1, steps 3 and 5):
//! what is kept on disk and how the lists are brought up to date. Nothing
//! here touches WebKit: the service runs [`refresh`] on a thread of its own
//! and hands what it compiled to WebKit's store on its main loop.
//!
//! Protection is off until a person turns it on, and nothing is fetched
//! before then. Turned on, each list is fetched, kept with what its server
//! said about it (its ETag, its date), and fetched again when its copy is
//! older than the list says to keep it (`! Expires:`; four days when it does
//! not say), asking the server whether it changed. A fetch that fails, or
//! brings back a list far smaller than the last, keeps the copy there is.
//!
//! The lists carry no signature (none of the lists' publishers sign them):
//! they come over HTTPS only, and the size check stands between a broken or
//! emptied list and the filters.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use vergence_protocol::web::{Keep, ListStatus};

/// A list Protection fetches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Its file name in the lists folder.
    pub id: String,
    pub name: String,
    pub address: String,
}

impl Source {
    /// The most bytes taken of this list, its parts with it.
    fn most(&self) -> usize {
        if self.id == MALICIOUS { MAX_MALICIOUS } else { MAX_LIST }
    }
}

/// The lists Protection uses: uBlock Origin's own defaults (EasyList,
/// EasyPrivacy, uBlock's filters, privacy, badware, quick-fix and unbreak
/// lists, Peter Lowe's server list and the malicious URL list), then the
/// person's own (`own`: name and address). With them all there are some
/// half a million filters: the addresses go to the address table, and WebKit
/// compiles the few thousand rules left, off the main loop and only when a
/// list changed; the filters in use stay until then.
/// `VERGENCE_PROTECTION_LISTS` names others in place of the four (`name=address`
/// each, `;` between), for tests with lists of their own.
pub fn sources(own: &[(String, String)], extras: &BTreeSet<String>) -> Vec<Source> {
    let mut all = default_sources();
    // A test's own lists (VERGENCE_PROTECTION_LISTS): the extras fetched from
    // nowhere, never the network.
    let test = std::env::var_os("VERGENCE_PROTECTION_LISTS").is_some();
    for (key, id, name, address) in EXTRAS {
        if extras.contains(*key) {
            let address = if test { format!("file:///nonexistent/{id}.txt") } else { (*address).into() };
            all.push(Source { id: (*id).into(), name: (*name).into(), address });
        }
    }
    for (name, address) in own {
        all.push(Source { id: own_id(address), name: name.clone(), address: address.clone() });
    }
    all
}

/// The file name in the lists folder for a list of the person's own: from
/// its address, so the same list keeps its copy.
pub fn own_id(address: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in address.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("own-{h:016x}")
}

/// Whether a person's own list may come from `address`: HTTPS only (the
/// lists carry no signature), or a file in a test (VERGENCE_PROTECTION_LISTS set).
pub fn address_allowed(address: &str) -> bool {
    let a = address.trim();
    let test = std::env::var_os("VERGENCE_PROTECTION_LISTS").is_some();
    a.len() <= 2048
        && !a.contains(char::is_whitespace)
        && (a.starts_with("https://") && a.len() > "https://".len() || test && a.starts_with("file:///"))
}

/// A name for a list added without one: its address's host (or file name).
pub fn name_for(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() { rest.rsplit('/').next().unwrap_or(rest).to_string() } else { host.to_string() }
}

/// The most lists of a person's own.
pub const MAX_OWN: usize = 32;

/// Our own list, built in (social.txt), always with the others: the social
/// networks' trackers, and a few others the test sites found getting through.
pub const SOCIAL: &str = include_str!("social.txt");
/// What the settings show for its address.
pub const SOCIAL_ADDRESS: &str = "built in";

/// Lists a person turns on in the settings, off until then: (name in the
/// settings file, its source). Cookie notices hidden: EasyList's cookie
/// list, in uBlock's form (it can break a site that waits for consent).
pub const EXTRAS: &[(&str, &str, &str, &str)] = &[(
    "cookie-notices",
    "easylist-cookie",
    "EasyList Cookie List",
    "https://secure.fanboy.co.nz/fanboy-cookiemonster_ubo.txt",
)];

fn default_sources() -> Vec<Source> {
    if let Ok(v) = std::env::var("VERGENCE_PROTECTION_LISTS") {
        return v
            .split(';')
            .filter_map(|part| part.split_once('='))
            .enumerate()
            // A test list named "uBlock ..." stands for uBlock's own (trusted scriptlets).
            .map(|(i, (name, address))| Source {
                id: if name.trim().starts_with("uBlock") { format!("ublock-test-{i}") } else { format!("list-{i}") },
                name: name.trim().to_string(),
                address: address.trim().to_string(),
            })
            .collect();
    }
    [
        ("easylist", "EasyList", "https://easylist.to/easylist/easylist.txt"),
        ("easyprivacy", "EasyPrivacy", "https://easylist.to/easylist/easyprivacy.txt"),
        // uBlock's lists as published whole (`.min`): the plain ones are mostly
        // `!#include` lines, a file for each year.
        ("ublock-filters", "uBlock filters", "https://ublockorigin.github.io/uAssets/filters/filters.min.txt"),
        (
            "ublock-privacy",
            "uBlock filters – Privacy",
            "https://ublockorigin.github.io/uAssets/filters/privacy.min.txt",
        ),
        (
            "ublock-badware",
            "uBlock filters – Badware risks",
            "https://ublockorigin.github.io/uAssets/filters/badware.min.txt",
        ),
        (
            "ublock-quick-fixes",
            "uBlock filters – Quick fixes",
            "https://ublockorigin.github.io/uAssets/filters/quick-fixes.min.txt",
        ),
        (
            "ublock-unbreak",
            "uBlock filters – Unbreak",
            "https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt",
        ),
        (
            "peter-lowe",
            "Peter Lowe's Ad and tracking server list",
            "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=hosts&showintro=1&mimetype=plaintext",
        ),
        (
            MALICIOUS,
            "Online Malicious URL Blocklist",
            "https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-ag-online.txt",
        ),
    ]
    .into_iter()
    .map(|(id, name, address)| Source { id: id.into(), name: name.into(), address: address.into() })
    .collect()
}

/// Where Protection keeps things.
#[derive(Debug, Clone)]
pub struct Paths {
    /// The settings file.
    pub settings: PathBuf,
    /// The lists as fetched, and what their servers said.
    pub lists: PathBuf,
    /// WebKit's store of compiled filters.
    pub store: PathBuf,
    /// The person's own filters ("My Filters").
    pub mine: PathBuf,
    /// What was blocked, by day and site (report.rs).
    pub report: PathBuf,
    /// The trails (trails.rs).
    pub trails: PathBuf,
    /// WebKit's cookies (SQLite).
    pub cookies: PathBuf,
    /// The watched pages (watches.rs).
    pub watches: PathBuf,
    /// The bookmarks (bookmarks.rs).
    pub bookmarks: PathBuf,
    /// The certificates the person accepted (certs.rs).
    pub certificates: PathBuf,
    /// The downloads' list (downloads.rs).
    pub downloads: PathBuf,
    /// Downloads for a drive people pull out, on their way (landing.rs).
    pub coming: PathBuf,
}

impl Paths {
    /// Under the person's home: settings in `~/.config/vergence`, lists and
    /// filters in `~/.local/share/vergence/web`.
    pub fn home() -> Option<Paths> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let data = home.join(".local/share/vergence/web");
        Some(Paths {
            settings: home.join(".config/vergence/protection"),
            mine: home.join(".config/vergence/protection-filters"),
            lists: data.join("lists"),
            store: data.join("filters"),
            report: data.join("blocked"),
            trails: data.join("trails"),
            watches: data.join("watches"),
            bookmarks: data.join("bookmarks"),
            certificates: data.join("certificates"),
            // Elsewhere for a test that downloads (VERGENCE_WEB_DOWNLOADS): the
            // list is shown by every Navigate of the home folder, and tests
            // share one.
            downloads: std::env::var_os("VERGENCE_WEB_DOWNLOADS")
                .map(PathBuf::from)
                .unwrap_or_else(|| data.join("downloads")),
            coming: data.join("coming"),
            cookies: data.join("cookies.sqlite"),
        })
    }

    /// What writes cut short left of these files (the history among them)
    /// removed: at the service's start, and as history is cleared.
    pub fn remove_unfinished(&self) {
        let pictures = crate::watches::picture_path(&self.watches, 0);
        // The service's own folders, everything in them; of the settings'
        // folder, its two files.
        for dir in [self.trails.parent(), Some(self.lists.as_path()), pictures.parent()].into_iter().flatten() {
            vergence_config::remove_unfinished(dir, |_| true);
        }
        if let Some(dir) = self.settings.parent() {
            vergence_config::remove_unfinished(dir, |file| file == "protection" || file == "protection-filters");
        }
    }
}

/// What the person chose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// Off until turned on.
    pub on: bool,
    /// Sites Protection leaves alone (each with everything under it).
    pub sites_off: BTreeSet<String>,
    /// Lists of the person's own: name and address.
    pub own: Vec<(String, String)>,
    /// The lists turned on in the settings ([`EXTRAS`], by their keys).
    pub extras: BTreeSet<String>,
    /// What is kept of a new site's cookies and data, and the sites with a
    /// setting of their own (each with everything under it).
    pub data_default: Keep,
    pub data_sites: BTreeMap<String, Keep>,
    /// Permissions' remembered answers: site and kind, allowed or not.
    pub permissions: BTreeMap<(String, String), bool>,
    /// Sites allowed to play sound by themselves (each with what is under it).
    pub autoplay: BTreeSet<String>,
    /// How many days of history are kept (0: all of it, as long as it lasts).
    pub history_days: u32,
}

/// The most sites with a data setting of their own, and remembered answers.
pub const MAX_SITE_SETTINGS: usize = vergence_protocol::web::MAX_SITE_DATA;

/// The kinds of permission whose answers are remembered.
pub const PERMISSION_KINDS: &[&str] = &["geolocation", "notifications", "camera", "microphone", "screen", "clipboard"];

fn keep_word(k: Keep) -> &'static str {
    match k {
        Keep::Keep => "keep",
        Keep::UntilQuit => "until-quit",
        Keep::Forget => "forget",
    }
}

fn keep_of(w: &str) -> Option<Keep> {
    match w {
        "keep" => Some(Keep::Keep),
        "until-quit" => Some(Keep::UntilQuit),
        "forget" => Some(Keep::Forget),
        _ => None,
    }
}

/// Whether `host` is `domain` or under it (`a.example.org` under `example.org`).
pub fn under(host: &str, domain: &str) -> bool {
    !domain.is_empty() && (host == domain || host.strip_suffix(domain).is_some_and(|h| h.ends_with('.')))
}

impl Settings {
    /// The settings in `path` (off, if there are none or they cannot be read).
    pub fn load(path: &Path) -> Settings {
        let mut s = Settings::default();
        let Ok(text) = std::fs::read_to_string(path) else { return s };
        for line in text.lines() {
            let mut words = line.split_whitespace();
            match (words.next(), words.next()) {
                (Some("protection"), Some(v)) => s.on = v == "on",
                (Some("site-off"), Some(site)) => {
                    if let Some(site) = site_name(site) {
                        s.sites_off.insert(site);
                    }
                }
                (Some("extra"), Some(key)) if EXTRAS.iter().any(|e| e.0 == key) => {
                    s.extras.insert(key.to_string());
                }
                (Some("history-days"), Some(d)) => s.history_days = d.parse().unwrap_or(0),
                (Some("data-default"), Some(k)) => {
                    if let Some(k) = keep_of(k) {
                        s.data_default = k;
                    }
                }
                // "data <site> keep|until-quit|forget"
                (Some("data"), Some(site)) if s.data_sites.len() < MAX_SITE_SETTINGS => {
                    if let (Some(site), Some(k)) = (site_name(site), words.next().and_then(keep_of)) {
                        s.data_sites.insert(site, k);
                    }
                }
                (Some("autoplay"), Some(site)) if s.autoplay.len() < MAX_SITE_SETTINGS => {
                    if let Some(site) = site_name(site) {
                        s.autoplay.insert(site);
                    }
                }
                // "permission <site> <kind> allow|deny"
                (Some("permission"), Some(site)) if s.permissions.len() < MAX_SITE_SETTINGS => {
                    let (kind, answer) = (words.next(), words.next());
                    if let (Some(site), Some(kind), Some(a @ ("allow" | "deny"))) = (site_name(site), kind, answer)
                        && PERMISSION_KINDS.contains(&kind)
                    {
                        s.permissions.insert((site, kind.to_string()), a == "allow");
                    }
                }
                // "list <address> <name...>"
                (Some("list"), Some(address)) if s.own.len() < MAX_OWN && address_allowed(address) => {
                    let name = words.collect::<Vec<_>>().join(" ");
                    if !s.own.iter().any(|(_, a)| a == address) {
                        let name = if name.is_empty() { name_for(address) } else { name };
                        s.own.push((name, address.to_string()));
                    }
                }
                _ => {}
            }
        }
        s
    }

    /// Written whole, through a file beside it (never half written).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut text = format!("protection {}\n", if self.on { "on" } else { "off" });
        for site in &self.sites_off {
            text.push_str(&format!("site-off {site}\n"));
        }
        for key in &self.extras {
            text.push_str(&format!("extra {key}\n"));
        }
        for (name, address) in &self.own {
            let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
            text.push_str(&format!("list {address} {name}\n"));
        }
        if self.history_days > 0 {
            text.push_str(&format!("history-days {}\n", self.history_days));
        }
        if self.data_default != Keep::Keep {
            text.push_str(&format!("data-default {}\n", keep_word(self.data_default)));
        }
        for (site, k) in &self.data_sites {
            text.push_str(&format!("data {site} {}\n", keep_word(*k)));
        }
        for ((site, kind), allow) in &self.permissions {
            text.push_str(&format!("permission {site} {kind} {}\n", if *allow { "allow" } else { "deny" }));
        }
        for site in &self.autoplay {
            text.push_str(&format!("autoplay {site}\n"));
        }
        write_whole(path, text.as_bytes())
    }

    /// The site with a data setting of its own that `host` is under (the
    /// nearest), if any.
    pub fn data_site_of(&self, host: &str) -> Option<&str> {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.data_sites.keys().map(String::as_str).filter(|s| under(&host, s)).max_by_key(|s| s.len())
    }

    /// What is kept of the cookies and data of a page on `host`.
    pub fn keep_for(&self, host: &str) -> Keep {
        self.data_site_of(host).map_or(self.data_default, |s| self.data_sites[s])
    }

    /// Whether a page on `host` may play sound by itself.
    pub fn autoplay_for(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.autoplay.iter().any(|s| under(&host, s))
    }

    /// `site`'s remembered answers: kind and allowed.
    pub fn permissions_of(&self, site: &str) -> Vec<(String, bool)> {
        self.permissions.iter().filter(|((s, _), _)| s == site).map(|((_, k), a)| (k.clone(), *a)).collect()
    }

    /// Which of WebKit's site data records (by their registrable domains) to
    /// forget now that pages on the `leaving` hosts are gone: a record a
    /// leaving host is under, when that host's data is forgotten on close and
    /// no page still open (`open`) is under it.
    pub fn forget_on_leave(&self, records: &[String], leaving: &[String], open: &[String]) -> Vec<usize> {
        (0..records.len())
            .filter(|&i| {
                let n = &records[i];
                leaving.iter().any(|h| under(h, n) && self.keep_for(h) == Keep::Forget)
                    && self.keep_for_record(n) == Keep::Forget
                    && !open.iter().any(|h| under(h, n))
            })
            .collect()
    }

    /// What is kept of a record (a registrable domain: WebKit keeps data by
    /// those, not by host): its own setting, or the most kept of the settings
    /// of hosts under it. A host forgotten on close does not wipe a sign-in
    /// kept on another host of the same domain; Keep wins over Until Quit,
    /// that over Forget.
    pub fn keep_for_record(&self, record: &str) -> Keep {
        let rank = |k: Keep| match k {
            Keep::Keep => 2,
            Keep::UntilQuit => 1,
            Keep::Forget => 0,
        };
        // The settings that name the record, a parent of it, or a host under
        // it; the default only when none does (it would otherwise outrank
        // every Forget under the record, Keep being the default).
        self.data_sites
            .iter()
            .filter(|(site, _)| under(site, record) || under(record, site))
            .map(|(_, k)| *k)
            .max_by_key(|k| rank(*k))
            .unwrap_or(self.data_default)
    }

    /// Which records to forget when the service starts with no pages open:
    /// those forgotten on close (left over from a crash or a logout), and
    /// those kept until the session ended when this is a new session.
    pub fn forget_at_start(&self, records: &[String], new_session: bool) -> Vec<usize> {
        (0..records.len())
            .filter(|&i| match self.keep_for_record(&records[i]) {
                Keep::Forget => true,
                Keep::UntilQuit => new_session,
                Keep::Keep => false,
            })
            .collect()
    }

    /// Whether Protection applies to a page on `host`.
    pub fn applies(&self, host: &str) -> bool {
        self.on && self.site_of(host).is_none()
    }

    /// The site in `sites_off` that `host` is under, if any.
    pub fn site_of(&self, host: &str) -> Option<&str> {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.sites_off.iter().map(String::as_str).find(|s| host == *s || host.ends_with(&format!(".{s}")))
    }
}

/// Which of WebKit's site data records belong to `site`: the record it is
/// under (its registrable domain), and any under it.
pub fn records_of(records: &[String], site: &str) -> Vec<usize> {
    (0..records.len()).filter(|&i| under(site, &records[i]) || under(&records[i], site)).collect()
}

/// The most blocked addresses kept per page for collapsing.
pub const MAX_COLLAPSE: usize = 1000;

/// The script that hides what was blocked (uBlock's "collapse"): every image,
/// frame, embedded object or medium in the page whose address is one of
/// `urls`, so a blocked ad leaves no empty box. Run in a world of our own
/// (WebView::run_isolated), after each batch of blocks and when the page has
/// loaded (an element the blocked load was for may come after the block).
pub fn collapse_script(urls: &[String]) -> String {
    let list: Vec<String> = urls.iter().map(|u| js_string(u)).collect();
    format!(
        "(function(urls){{const set=new Set(urls);\
         const abs=function(u){{try{{return new URL(u,document.baseURI).href}}catch(e){{return u}}}};\
         for(const el of document.querySelectorAll('img,iframe,frame,embed,object,video,audio,source')){{\
         const s=el.currentSrc||el.src||el.data||el.getAttribute('src')||'';\
         if(s&&set.has(abs(s))){{const t=el.tagName==='SOURCE'?el.parentElement:el;\
         if(t)t.style.setProperty('display','none','important')}}}}}})([{}]);",
        list.join(",")
    )
}

/// A JavaScript string literal of `s` (quotes, backslashes, line breaks and
/// the rest of the control characters escaped; `<` too, harmless anywhere).
pub(crate) fn js_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '<' => out.push_str("\\u003c"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What a page's remembered permissions are kept under: its own host (never
/// a parent site a setting names, as github.io: its pages are other people's),
/// with its port when not the scheme's own; HTTPS only, or this machine over
/// HTTP (a secure origin to browsers too); "" otherwise: a page over HTTP is
/// asked every time, its answer could be anyone's on the network.
pub fn permission_key(uri: &str) -> String {
    let (rest, default_port) = if let Some(r) = uri.strip_prefix("https://") {
        (r, "443")
    } else if let Some(r) = uri.strip_prefix("http://")
        && matches!(host_of(uri).as_str(), "localhost" | "127.0.0.1" | "[::1]" | "::1")
    {
        (r, "80")
    } else {
        return String::new();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = host_of(uri);
    if host.is_empty() {
        return String::new();
    }
    let port = authority
        .rsplit_once(':')
        .map(|(_, p)| p)
        .filter(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()) && *p != default_port);
    let Some(name) = site_name(&host) else { return String::new() };
    match port {
        Some(p) if !name.ends_with(']') || authority.ends_with(&format!("]:{p}")) => format!("{name}:{p}"),
        _ => name,
    }
}

/// A site's name as the settings keep it: lowercase, no `www.`; None if it
/// is not a name.
pub fn site_name(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('.').to_ascii_lowercase();
    let s = s.strip_prefix("www.").unwrap_or(&s).to_string();
    let ok = !s.is_empty()
        && s.len() <= 253
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-' || c == b':' || c == b'[' || c == b']')
        && !s.starts_with('.');
    ok.then_some(s)
}

/// The host of an address (`https://user@a.example:8080/x` gives
/// `a.example`), lowercase; "" when it has none.
pub fn host_of(uri: &str) -> String {
    let Some((scheme, rest)) = uri.split_once("://") else { return String::new() };
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return String::new();
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if authority.starts_with('[') {
        authority.split_once(']').map_or(authority, |(h, _)| h).trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    };
    host.to_ascii_lowercase()
}

/// `bytes` as the whole of `path`: written beside it owner-only (settings
/// say where the person browses), synced, then put in its place (a power
/// cut never leaves it half written or empty).
pub fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    vergence_config::write_private(path, bytes)
}

/// What is known of a list's copy (kept beside it as `<id>.meta`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meta {
    pub etag: String,
    pub modified: String,
    /// When it was fetched or found unchanged (seconds since 1970).
    pub fetched: u64,
    /// How long the copy is good for, in seconds.
    pub expires: u64,
    /// Why the last fetch failed.
    pub error: String,
    /// Where the copy came from: one from elsewhere is due at once, and what
    /// that server said of it means nothing to this one.
    pub address: String,
}

impl Meta {
    fn load(path: &Path) -> Meta {
        let mut m = Meta::default();
        let Ok(text) = std::fs::read_to_string(path) else { return m };
        for line in text.lines() {
            let (k, v) = line.split_once(' ').unwrap_or((line, ""));
            match k {
                "etag" => m.etag = v.to_string(),
                "modified" => m.modified = v.to_string(),
                "fetched" => m.fetched = v.parse().unwrap_or(0),
                "expires" => m.expires = v.parse().unwrap_or(0),
                "error" => m.error = v.to_string(),
                "address" => m.address = v.to_string(),
                _ => {}
            }
        }
        m
    }

    fn save(&self, path: &Path) -> std::io::Result<()> {
        let one = |s: &str| s.replace(['\r', '\n'], " ");
        let text = format!(
            "etag {}\nmodified {}\nfetched {}\nexpires {}\nerror {}\naddress {}\n",
            one(&self.etag),
            one(&self.modified),
            self.fetched,
            self.expires,
            one(&self.error),
            one(&self.address)
        );
        write_whole(path, text.as_bytes())
    }
}

/// A copy is good this long when its list does not say.
pub const DEFAULT_EXPIRES: u64 = 4 * 86_400;

/// What a fetch brought back.
#[derive(Debug, Clone, Default)]
pub struct Fetched {
    /// 200 with a body, or 304: unchanged.
    pub status: u16,
    pub body: Vec<u8>,
    pub etag: String,
    pub modified: String,
}

/// Fetches an address with some request headers, taking no more than so many
/// bytes (an answer over it is an error, or a body longer than it).
pub type Fetch<'a> = &'a dyn Fn(&str, &[(String, String)], usize) -> Result<Fetched, String>;

/// What a refresh found.
#[derive(Debug, Default)]
pub struct Refreshed {
    pub lists: Vec<ListStatus>,
    /// The filters made from every list there is a copy of (None: none).
    pub compiled: Option<vergence_filter::Compiled>,
    /// The filters are what they were last time (WebKit's copies are good).
    pub unchanged: bool,
    /// Something to tell over all the lists ("" if nothing).
    pub error: String,
    /// How many of the person's own filters are in effect.
    pub mine: u32,
    /// The scriptlet rules of every list, by the sites they run on.
    pub scriptlets: Vec<vergence_filter::scriptlet::Group>,
    /// The element hiding for named sites, by site (style sheets, not
    /// WebKit's filters).
    pub styles: Vec<vergence_filter::styles::Style>,
    /// The generic element hiding, by the names a page has (style sheets,
    /// not WebKit's filters).
    pub generic: vergence_filter::generic::Generic,
    /// Scriptlets the lists call that are not ours yet, by name, with how
    /// many rules call each.
    pub missing: std::collections::BTreeMap<String, u32>,
}

/// Whether a list may carry trusted scriptlets (which can rewrite any
/// response): uBlock Origin's own lists, as uBlock does.
pub fn trusted(id: &str) -> bool {
    id.starts_with("ublock-")
}

/// The largest list taken (EasyList is about 2 MB).
const MAX_LIST: usize = 32 * 1024 * 1024;

/// The malicious URL list, and the most taken of it: it names every bad
/// address known to be up, and grows by the hundred thousand when one host is
/// flooded with them (38 MB at the time of writing). They go to the address
/// table, whose lookups cost the same at any size.
const MALICIOUS: &str = "urlhaus";
const MAX_MALICIOUS: usize = 128 * 1024 * 1024;

/// A list this long is no broken answer, however long the last one was.
const PLAINLY_A_LIST: u32 = 1000;

/// The most parts (`!#include`) one list is made of.
const MAX_PARTS: usize = 64;

/// The address of a list's part: a file beside the list or below it, never
/// elsewhere (as uBlock does), so a list cannot send Protection to another
/// server.
fn part_address(list: &str, part: &str) -> Option<String> {
    let plain = !part.is_empty()
        && part.len() <= 256
        && part.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
        && part.split('/').all(|p| !p.is_empty() && p != "." && p != "..");
    let list = list.split(['?', '#']).next()?;
    let (folder, _) = list.split_once("://")?.1.rsplit_once('/')?;
    let scheme = list.split_once("://")?.0;
    plain.then(|| format!("{scheme}://{folder}/{part}"))
}

/// A list is asked for again this soon when a part of it could not be
/// reached and there was no whole copy to keep.
const PART_AGAIN: u64 = 3600;

/// A list, its parts in it.
struct Whole {
    text: String,
    /// It named parts.
    in_parts: bool,
    /// What to tell of parts left out ("" if none was).
    told: String,
    /// A part could not be reached: worth asking again soon.
    again: bool,
}

/// A list with its parts put where it names them, one level deep, `most`
/// bytes in all. A part that cannot be reached is an error when there is a
/// copy to keep (`copy`), else it is left out.
fn with_parts(address: &str, text: String, most: usize, copy: bool, fetch: Fetch) -> Result<Whole, String> {
    let parts = vergence_filter::includes(&text);
    if parts.is_empty() {
        return Ok(Whole { text, in_parts: false, told: String::new(), again: false });
    }
    let mut again = false;
    let mut out = String::with_capacity(text.len());
    let mut room = most.saturating_sub(text.len());
    let mut told = String::new();
    let mut next = parts.into_iter().take(MAX_PARTS).peekable();
    for (n, line) in text.lines().enumerate() {
        if let Some((_, name)) = next.next_if(|(at, _)| *at == n)
            && let Some(from) = part_address(address, &name)
        {
            let f = match fetch(&from, &[], room) {
                Err(e) if copy => return Err(e),
                f => f,
            };
            if let Ok(f) = &f
                && f.status == 200
                && f.body.len() <= room
            {
                room -= f.body.len();
                // Its title and how long it is good for are not the list's.
                for l in String::from_utf8_lossy(&f.body).lines() {
                    let about = l.trim().strip_prefix('!').map(str::trim_start);
                    if !about.is_some_and(|a| a.starts_with("Title:") || a.starts_with("Expires:")) {
                        out.push_str(l);
                        out.push('\n');
                    }
                }
                continue;
            }
            told = match f {
                Ok(f) if f.status == 200 => format!("Its part {name} was too large, and is left out."),
                Ok(f) => format!("Its part {name} is missing: the server answered {}.", f.status),
                Err(e) => {
                    again = true;
                    format!("Its part {name} could not be fetched: {e}")
                }
            };
        }
        out.push_str(line);
        out.push('\n');
    }
    Ok(Whole { text: out, in_parts: true, told, again })
}

/// Brings the lists up to date (each fetched if due, or all if `force`)
/// and makes the filters from them and the person's own (`mine`, in the
/// lists' language). Runs off the main loop: it waits on the network.
pub fn refresh(sources: &[Source], mine: &str, paths: &Paths, now: u64, force: bool, fetch: Fetch) -> Refreshed {
    let mut out = Refreshed::default();
    let _ = std::fs::create_dir_all(&paths.lists);
    let mut parsed = Vec::new();
    for src in sources {
        let text_path = paths.lists.join(format!("{}.txt", src.id));
        let meta_path = paths.lists.join(format!("{}.meta", src.id));
        let mut meta = Meta::load(&meta_path);
        let mut text = std::fs::read_to_string(&text_path).ok();
        let parse = |t: &str| vergence_filter::parse_with(t, trusted(&src.id));
        let mut list = text.as_deref().map(parse);
        let good_for = if meta.expires == 0 { DEFAULT_EXPIRES } else { meta.expires };
        let moved = meta.address != src.address;
        if moved {
            meta.etag.clear();
            meta.modified.clear();
        }
        if force || moved || text.is_none() || now >= meta.fetched.saturating_add(good_for) {
            let mut headers = Vec::new();
            if text.is_some() {
                if !meta.etag.is_empty() {
                    headers.push(("If-None-Match".to_string(), meta.etag.clone()));
                }
                if !meta.modified.is_empty() {
                    headers.push(("If-Modified-Since".to_string(), meta.modified.clone()));
                }
            }
            // The list whole, its parts in it.
            let (mut told, mut again) = (String::new(), false);
            let got = fetch(&src.address, &headers, src.most()).and_then(|mut f| {
                if f.status == 200 && f.body.len() <= src.most() {
                    let plain = String::from_utf8_lossy(&f.body).into_owned();
                    let whole = with_parts(&src.address, plain, src.most(), text.is_some(), fetch)?;
                    // The server speaks for the list's own file only: a part
                    // may change while it does not, so it is asked for whole.
                    if whole.in_parts {
                        f.etag.clear();
                        f.modified.clear();
                    }
                    f.body = whole.text.into_bytes();
                    (told, again) = (whole.told, whole.again);
                }
                Ok(f)
            });
            if got.as_ref().is_ok_and(|f| matches!(f.status, 200 | 304)) {
                meta.address = src.address.clone();
            }
            match got {
                Ok(f) if f.status == 304 && text.is_some() => {
                    meta.fetched = now;
                    meta.error.clear();
                }
                Ok(f) if f.status == 200 && f.body.len() > src.most() => {
                    meta.error = "The list was too large; the last copy is kept.".into();
                    meta.fetched = now;
                }
                Ok(f) if f.status == 200 => {
                    let new_text = String::from_utf8_lossy(&f.body).into_owned();
                    let new_list = parse(&new_text);
                    let before = list.as_ref().map_or(0, |l| l.carried());
                    // Nearly empty (a tenth of what it was, or nothing): a
                    // broken answer, the last copy kept until the next time it
                    // is due. One still long is taken, however much it shrank:
                    // the malicious URL list does, when a flood is cleaned up.
                    let now_carried = new_list.carried();
                    if now_carried == 0 || now_carried < before / 10 && now_carried < PLAINLY_A_LIST {
                        meta.error = "The list came back nearly empty; the last copy is kept.".into();
                        meta.fetched = now;
                    } else if let Err(e) = write_whole(&text_path, new_text.as_bytes()) {
                        meta.error = format!("It could not be kept: {e}");
                    } else {
                        meta = Meta {
                            etag: f.etag,
                            modified: f.modified,
                            fetched: now,
                            expires: if again { PART_AGAIN } else { new_list.expires.unwrap_or(DEFAULT_EXPIRES) },
                            error: told,
                            address: src.address.clone(),
                        };
                        text = Some(new_text);
                        list = Some(new_list);
                    }
                }
                Ok(f) => meta.error = format!("The server answered {}.", f.status),
                Err(e) => meta.error = e,
            }
            let _ = meta.save(&meta_path);
        }
        let (filters, carried) = list.as_ref().map_or((0, 0), |l| (l.filters, l.carried()));
        out.lists.push(ListStatus {
            name: src.name.clone(),
            address: src.address.clone(),
            filters,
            carried,
            updated: if text.is_some() { meta.fetched } else { 0 },
            error: meta.error.clone(),
        });
        if let Some(l) = list {
            parsed.push(l);
        }
    }
    if parsed.is_empty() {
        out.error = "No list could be fetched yet.".into();
    }
    // The social trackers, built in: blocked whatever came over the network.
    let social = vergence_filter::parse(SOCIAL);
    out.lists.push(ListStatus {
        name: "Vergence's own list".into(),
        address: SOCIAL_ADDRESS.into(),
        filters: social.filters,
        carried: social.carried(),
        updated: 0,
        error: String::new(),
    });
    parsed.push(social);
    let own = vergence_filter::parse(mine);
    out.mine = own.carried() as u32;
    if own.carried() > 0 {
        parsed.push(own);
    }
    let refs: Vec<_> = parsed.iter().collect();
    out.scriptlets = vergence_filter::scriptlet::groups(&refs);
    for l in &parsed {
        for (name, n) in &l.missing_scriptlets {
            *out.missing.entry(name.clone()).or_default() += n;
        }
    }
    // The addresses to the table (when the page processes look it up), the
    // rest to WebKit's content rules.
    let compiled = if TABLE.load(std::sync::atomic::Ordering::Relaxed) {
        let table = vergence_filter::table::Table::build(&refs);
        let bytes = table.to_bytes();
        let path = paths.lists.join(TABLE_FILE);
        if std::fs::read(&path).ok().as_deref() != Some(&bytes[..])
            && let Err(e) = write_whole(&path, &bytes)
        {
            out.error = format!("The address table could not be kept: {e}");
        }
        vergence_filter::compile_narrowed(
            &refs,
            vergence_filter::compile::MAX_RULES,
            &table.taken,
            &table.narrowed,
            true,
        )
    } else {
        vergence_filter::compile_except(&refs, vergence_filter::compile::MAX_RULES, &Default::default(), true)
    };
    out.styles = vergence_filter::styles::styles(&refs);
    out.generic = vergence_filter::generic::generic(&refs);
    let digest = digest(&compiled.filters);
    let digest_path = paths.lists.join("compiled");
    out.unchanged = std::fs::read_to_string(&digest_path).is_ok_and(|d| d.trim() == digest);
    out.compiled = Some(compiled);
    out
}

/// Whether the addresses go to the table (vergence_filter::table) rather
/// than WebKit's content rules: set when the page processes look it up.
static TABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The table's file, in the lists' folder.
pub const TABLE_FILE: &str = "table";

/// From now on, the addresses to the table (`true`) or WebKit's rules.
pub fn use_table(on: bool) {
    TABLE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The kept table put where the page processes read it (`to`), if it is
/// another: written beside it and renamed over it, so a process still
/// reading the one there reads it whole.
pub fn publish_table(paths: &Paths, to: &Path) {
    let Ok(kept) = std::fs::read(paths.lists.join(TABLE_FILE)) else {
        let _ = std::fs::remove_file(to);
        return;
    };
    if std::fs::read(to).ok().as_deref() != Some(&kept[..]) {
        let _ = write_whole(to, &kept);
    }
}

/// Pop-ups Protection blocks (`$popup`, Protection milestone 4): judged
/// here, when a page asks for a new window, by the table file's rules
/// (vergence_filter::rules), as the page processes judge the rest: a pop-up
/// is never a request of theirs.
struct Popups {
    /// The table file it was made from (inode, size, modified).
    id: (u64, u64, i64),
    matcher: vergence_filter::rules::Matcher,
    let_be: Vec<String>,
    on: bool,
    sites_off: Vec<String>,
}

thread_local! {
    /// WebKit asks on the service's main thread only.
    static POPUPS: std::cell::RefCell<Option<Popups>> = const { std::cell::RefCell::new(None) };
}

/// The pop-up rules from the table at `table` (made again only when the
/// file changed), with Protection's settings.
pub fn set_popups(table: &Path, settings: &Settings) {
    use std::os::unix::fs::MetadataExt;
    let id = std::fs::metadata(table).ok().map(|m| (m.ino(), m.size(), m.mtime()));
    let (on, sites_off): (bool, Vec<String>) = (settings.on, settings.sites_off.iter().cloned().collect());
    POPUPS.with(|p| {
        let mut p = p.borrow_mut();
        if let (Some(have), Some(id)) = (p.as_mut(), id)
            && have.id == id
        {
            (have.on, have.sites_off) = (on, sites_off);
            return;
        }
        *p = id.and_then(|id| {
            let bytes = std::fs::read(table).ok()?;
            let view = vergence_filter::table::View::new(&bytes)?;
            let mut list = vergence_filter::parse(view.rules_text());
            // Only what is for pop-ups (a filter naming no type is not).
            list.network.retain(|n| n.types.is_some_and(|t| t.has(vergence_filter::Types::POPUP)));
            let matcher = vergence_filter::rules::Matcher::build(&[&list]);
            Some(Popups { id, matcher, let_be: view.let_be_sites(), on, sites_off })
        });
    });
}

/// Whether Protection blocks a pop-up for `url` that the page at `opener` asked for.
pub fn popup_blocked(url: &str, opener: &str) -> bool {
    POPUPS.with(|p| {
        p.borrow().as_ref().is_some_and(|p| {
            let site = host_of(opener);
            if !p.on || p.sites_off.iter().any(|s| under(&site, s)) {
                return false;
            }
            let req = vergence_filter::rules::Request {
                url,
                page: opener,
                kind: Some(vergence_filter::Types::POPUP),
                third_party: None,
            };
            p.matcher.blocks(&req, p.let_be.iter().any(|s| under(&site, s)))
        })
    })
}

/// Text for an HTML page: the characters that mean something there escaped.
fn html_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The page shown in place of one Protection blocked outright (on a list
/// of harmful or unwanted sites: Badware, URLhaus and the like).
pub fn blocked_page(url: &str) -> String {
    let host = html_text(&host_of(url));
    let url = html_text(url);
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"light dark\">\
         <title>Blocked: {host}</title><style>\
         body {{ font: 15px system-ui, sans-serif; margin: 0; min-height: 100vh; display: flex; \
         align-items: center; justify-content: center }}\
         main {{ max-width: 34em; padding: 2em }} h1 {{ font-size: 1.4em; margin: 0 0 0.6em }}\
         p {{ line-height: 1.5; margin: 0.6em 0 }} code {{ word-break: break-all; opacity: 0.75 }}\
         </style></head><body><main><h1>Protection blocked this page</h1>\
         <p><b>{host}</b> is on one of Protection's lists of harmful or unwanted sites, so Navigate did not open it.</p>\
         <p><code>{url}</code></p>\
         <p>To open it anyway, turn Protection off for this site from the shield in the toolbar, then reload.</p>\
         </main></body></html>"
    )
}

/// The policy our page process extension is told: the table's path, whether
/// Protection is on, the sites it is off for, and the hosts that are not
/// answering (waiting.rs), refused whether it is on or not.
pub fn table_policy(table: &Path, settings: &Settings, silent: &[String]) -> String {
    vergence_web_extension::Policy {
        table: table.to_string_lossy().into_owned(),
        on: settings.on,
        sites_off: settings.sites_off.iter().cloned().collect(),
        silent: silent.to_vec(),
    }
    .to_text()
}

/// Marks the filters as in WebKit's store (after it compiled them), so an
/// unchanged set is loaded from there next time rather than compiled again.
pub fn mark_stored(paths: &Paths, filters: &[String]) {
    let _ = write_whole(&paths.lists.join("compiled"), format!("{}\n", digest(filters)).as_bytes());
}

/// A fingerprint of the filters (FNV-1a over their bytes and count): whether
/// they changed, not a guard against anyone.
fn digest(filters: &[String]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for f in filters {
        for b in f.bytes().chain([0u8]) {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}-{}", filters.len())
}

/// Seconds since 1970.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Fetches over HTTPS (vergence-http, the system's TLS through its helper);
/// `file://` addresses are read from disk (tests' own lists).
pub fn fetch(address: &str, headers: &[(String, String)], most: usize) -> Result<Fetched, String> {
    if let Some(path) = address.strip_prefix("file://") {
        // Only a test's own lists (named by VERGENCE_PROTECTION_LISTS), and
        // no more than a list may be.
        if std::env::var_os("VERGENCE_PROTECTION_LISTS").is_none() {
            return Err("Lists are fetched over HTTPS only.".into());
        }
        let mut body = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, most as u64 + 1), &mut body))
            .map_err(|e| format!("{path}: {e}"))?;
        return Ok(Fetched { status: 200, body, ..Default::default() });
    }
    let url = vergence_http::Url::parse(address).map_err(|e| format!("{e}"))?;
    if !url.https {
        return Err("Lists are fetched over HTTPS only.".into());
    }
    let tls = vergence_tls::Tls::system().ok_or("HTTPS is not available (the TLS helper is missing).")?;
    let opts = vergence_http::Options {
        tls: Some(std::sync::Arc::new(tls)),
        max_body: most as u64 + 1,
        answer: std::time::Duration::from_secs(120),
        headers: headers.to_vec(),
        ..Default::default()
    };
    let r = vergence_http::get(&url, &opts).map_err(|e| format!("{e}"))?;
    let status = r.status();
    let etag = r.head.header("etag").unwrap_or("").to_string();
    let modified = r.head.header("last-modified").unwrap_or("").to_string();
    let body = if status == 200 { r.bytes().map_err(|e| format!("{e}"))? } else { Vec::new() };
    Ok(Fetched { status, body, etag, modified })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_are_kept_by_origin() {
        assert_eq!(permission_key("https://www.Maps.Example/a"), "maps.example");
        assert_eq!(permission_key("https://maps.example:443/a"), "maps.example");
        assert_eq!(permission_key("https://maps.example:8443/a"), "maps.example:8443");
        assert_eq!(permission_key("https://u:pw@maps.example/a"), "maps.example");
        assert_eq!(permission_key("http://maps.example/a"), "", "never over HTTP");
        assert_eq!(permission_key("http://127.0.0.1:8000/a"), "127.0.0.1:8000", "this machine is");
        assert_eq!(permission_key("file:///home/u/a.html"), "");
    }

    #[test]
    fn a_domain_keeps_what_any_of_its_hosts_keeps() {
        let mut s = Settings { data_default: Keep::Keep, ..Default::default() };
        s.data_sites.insert("mail.example.org".into(), Keep::Forget);
        s.data_sites.insert("www.example.org".into(), Keep::Keep);
        s.data_sites.insert("tracker.example".into(), Keep::Forget);
        let records = vec!["example.org".to_string(), "tracker.example".to_string()];
        assert_eq!(s.keep_for_record("example.org"), Keep::Keep, "a sign-in kept on www is not wiped");
        assert_eq!(s.forget_on_leave(&records, &["mail.example.org".into()], &[]), Vec::<usize>::new());
        assert_eq!(s.forget_on_leave(&records, &["tracker.example".into()], &[]), vec![1]);
        assert_eq!(s.forget_at_start(&records, false), vec![1]);
        // One host set to Forget, the default Keep: its domain's data goes.
        let mut s = Settings { data_default: Keep::Keep, ..Default::default() };
        s.data_sites.insert("mail.example.org".into(), Keep::Forget);
        assert_eq!(s.keep_for_record("example.org"), Keep::Forget);
        assert_eq!(s.forget_on_leave(&records, &["mail.example.org".into()], &[]), vec![0]);
    }
    use std::cell::RefCell;

    fn tmp(name: &str) -> Paths {
        let d = std::env::temp_dir().join(format!("vergence-protection-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        Paths {
            settings: d.join("settings"),
            lists: d.join("lists"),
            store: d.join("filters"),
            mine: d.join("mine"),
            report: d.join("blocked"),
            trails: d.join("trails"),
            watches: d.join("watches"),
            bookmarks: d.join("bookmarks"),
            certificates: d.join("certificates"),
            downloads: d.join("downloads"),
            coming: d.join("coming"),
            cookies: d.join("cookies.sqlite"),
        }
    }

    fn src() -> Vec<Source> {
        vec![Source { id: "a".into(), name: "A".into(), address: "https://lists.example/a.txt".into() }]
    }

    const LIST: &str = "! Title: A\n! Expires: 2 days\n||ads.example^\n||track.example^\n##.banner\n";

    #[test]
    fn settings_kept_and_read() {
        let p = tmp("settings");
        assert_eq!(Settings::load(&p.settings), Settings::default(), "off when there are none");
        let mut s = Settings { on: true, ..Default::default() };
        s.sites_off.insert("shop.example".into());
        s.save(&p.settings).unwrap();
        let back = Settings::load(&p.settings);
        assert_eq!(back, s);
        assert!(!back.applies("shop.example"));
        assert!(!back.applies("www.shop.example"));
        assert!(back.applies("othershop.example"));
        assert!(!Settings::default().applies("a.example"), "off applies nowhere");
        let _ = std::fs::remove_dir_all(p.settings.parent().unwrap());
    }

    #[test]
    fn hosts_and_sites() {
        assert_eq!(host_of("https://user@A.Example:8080/x?y"), "a.example");
        assert_eq!(host_of("http://[::1]:80/"), "::1");
        assert_eq!(host_of("about:blank"), "");
        assert_eq!(host_of("file:///home/u/a.html"), "");
        assert_eq!(site_name("WWW.Example.org."), Some("example.org".into()));
        assert_eq!(site_name("a b"), None);
    }

    #[test]
    fn fetched_when_due_and_asked_if_changed() {
        let p = tmp("refresh");
        let asked: RefCell<Vec<Vec<(String, String)>>> = RefCell::new(Vec::new());
        let ok = |_: &str, h: &[(String, String)], _: usize| {
            asked.borrow_mut().push(h.to_vec());
            Ok(Fetched { status: 200, body: LIST.into(), etag: "\"v1\"".into(), modified: String::new() })
        };
        let r = refresh(&src(), "", &p, 1000, false, &ok);
        assert!(r.error.is_empty());
        assert_eq!(r.lists[0].carried, 3);
        assert_eq!(r.lists[0].updated, 1000);
        assert!(!r.unchanged);
        mark_stored(&p, &r.compiled.as_ref().unwrap().filters);
        assert!(asked.borrow()[0].is_empty(), "the first fetch asks for all");

        // Not due yet (the list says two days): not fetched; the filters unchanged.
        let r = refresh(&src(), "", &p, 1000 + 86_400, false, &ok);
        assert_eq!(asked.borrow().len(), 1);
        assert!(r.unchanged);

        // Due: asked whether it changed; the server says no.
        let same = |_: &str, h: &[(String, String)], _: usize| {
            asked.borrow_mut().push(h.to_vec());
            Ok(Fetched { status: 304, ..Default::default() })
        };
        let r = refresh(&src(), "", &p, 1000 + 3 * 86_400, false, &same);
        assert_eq!(asked.borrow()[1], vec![("If-None-Match".to_string(), "\"v1\"".to_string())]);
        assert_eq!(r.lists[0].updated, 1000 + 3 * 86_400);
        assert!(r.unchanged);
        let _ = std::fs::remove_dir_all(p.lists.parent().unwrap());
    }

    #[test]
    fn a_bad_fetch_keeps_the_copy() {
        let p = tmp("bad");
        let ok = |_: &str, _: &[(String, String)], _: usize| {
            Ok(Fetched { status: 200, body: LIST.into(), ..Default::default() })
        };
        refresh(&src(), "", &p, 1000, false, &ok);
        let empty = |_: &str, _: &[(String, String)], _: usize| {
            Ok(Fetched { status: 200, body: b"! nothing\n".to_vec(), ..Default::default() })
        };
        let r = refresh(&src(), "", &p, 1000, true, &empty);
        assert_eq!(r.lists[0].carried, 3, "the last copy kept");
        assert!(r.lists[0].error.contains("nearly empty"));
        assert!(r.compiled.is_some());
        let down = |_: &str, _: &[(String, String)], _: usize| Err("unreachable".to_string());
        let r = refresh(&src(), "", &p, 1000, true, &down);
        assert_eq!(r.lists[0].error, "unreachable");
        assert_eq!(r.lists[0].carried, 3);
        let _ = std::fs::remove_dir_all(p.lists.parent().unwrap());
    }

    #[test]
    fn a_list_is_fetched_with_its_parts() {
        let p = tmp("parts");
        let asked: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let get = |a: &str, h: &[(String, String)], _: usize| {
            assert!(h.is_empty(), "a list in parts is asked for whole");
            asked.borrow_mut().push(a.to_string());
            let body = match a {
                "https://lists.example/a.txt" => {
                    "! Expires: 2 days\n||one.example^\n!#include sub/b.txt\n!#if env_firefox\n!#include no.txt\n!#endif\n\
                     !#include ../up.txt\n!#include https://other.example/c.txt\n!#include gone.txt\n||last.example^\n"
                }
                "https://lists.example/sub/b.txt" => {
                    "! Title: B\n! Expires: 9 days\n||two.example^\n!#include deeper.txt\n"
                }
                _ => return Ok(Fetched { status: 404, ..Default::default() }),
            };
            Ok(Fetched { status: 200, body: body.into(), etag: "\"v1\"".into(), ..Default::default() })
        };
        let r = refresh(&src(), "", &p, 1000, false, &get);
        assert_eq!(
            *asked.borrow(),
            ["https://lists.example/a.txt", "https://lists.example/sub/b.txt", "https://lists.example/gone.txt"]
        );
        assert_eq!(r.lists[0].carried, 3);
        assert!(r.lists[0].error.contains("gone.txt"), "{}", r.lists[0].error);
        // Good for as long as the list says, not its part; then whole again.
        refresh(&src(), "", &p, 1000 + 86_400, false, &get);
        assert_eq!(asked.borrow().len(), 3);
        refresh(&src(), "", &p, 1000 + 3 * 86_400, false, &get);
        assert_eq!(asked.borrow().len(), 6);
        // A part that cannot be reached: the last copy, whole, is kept.
        let cut = |a: &str, _: &[(String, String)], _: usize| {
            if a.ends_with("a.txt") {
                Ok(Fetched {
                    status: 200,
                    body: b"||one.example^\n!#include sub/b.txt\n".to_vec(),
                    ..Default::default()
                })
            } else {
                Err("unreachable".to_string())
            }
        };
        let r = refresh(&src(), "", &p, 1000, true, &cut);
        assert_eq!((r.lists[0].carried, r.lists[0].error.as_str()), (3, "unreachable"));
        // With no copy: what there is of it, and asked again within the hour.
        let _ = std::fs::remove_dir_all(&p.lists);
        let r = refresh(&src(), "", &p, 1000, false, &cut);
        assert_eq!(r.lists[0].carried, 1);
        assert!(r.lists[0].error.contains("sub/b.txt"), "{}", r.lists[0].error);
        let r = refresh(&src(), "", &p, 1000 + PART_AGAIN, false, &get);
        assert_eq!(r.lists[0].carried, 3);
        let _ = std::fs::remove_dir_all(p.lists.parent().unwrap());
    }

    #[test]
    fn a_list_that_moved_is_fetched_at_once() {
        let p = tmp("moved");
        let get = |_: &str, h: &[(String, String)], _: usize| {
            assert!(h.is_empty(), "the other server's tag is not sent");
            Ok(Fetched { status: 200, body: LIST.into(), etag: "\"v1\"".into(), ..Default::default() })
        };
        refresh(&src(), "", &p, 1000, false, &get);
        let mut there = src();
        there[0].address = "https://lists.example/whole.txt".into();
        let r = refresh(&there, "", &p, 1001, false, &get);
        assert_eq!(r.lists[0].updated, 1001);
        let none = |_: &str, _: &[(String, String)], _: usize| panic!("not due");
        refresh(&there, "", &p, 1002, false, &none);
        let _ = std::fs::remove_dir_all(p.lists.parent().unwrap());
    }

    #[test]
    fn a_long_list_may_shrink() {
        let p = tmp("shrink");
        let long = |n: usize| (0..n).map(|i| format!("||h{i}.example^\n")).collect::<String>();
        let of = |n: usize| {
            move |_: &str, _: &[(String, String)], _: usize| {
                Ok(Fetched { status: 200, body: long(n).into(), ..Default::default() })
            }
        };
        refresh(&src(), "", &p, 1000, false, &of(20_000));
        let r = refresh(&src(), "", &p, 1000, true, &of(1500));
        assert_eq!((r.lists[0].carried, r.lists[0].error.as_str()), (1500, ""));
        let r = refresh(&src(), "", &p, 1000, true, &of(100));
        assert_eq!(r.lists[0].carried, 1500);
        let _ = std::fs::remove_dir_all(p.lists.parent().unwrap());
    }

    #[test]
    fn nothing_fetched_is_told() {
        let p = tmp("none");
        let down = |_: &str, _: &[(String, String)], _: usize| Err("offline".to_string());
        let r = refresh(&src(), "", &p, 1000, false, &down);
        // The built-in social list is made into filters all the same.
        assert!(r.compiled.is_some());
        assert_eq!(r.lists[0].updated, 0);
        assert_eq!(r.lists.last().unwrap().address, SOCIAL_ADDRESS);
        assert!(!r.error.is_empty());
        let _ = std::fs::remove_dir_all(p.lists.parent().unwrap());
    }

    #[test]
    fn own_lists_and_filters() {
        let p = tmp("own");
        let mut s = Settings { on: true, ..Default::default() };
        s.own.push(("Mine".into(), "https://lists.example/mine.txt".into()));
        s.own.push(("lists.example".into(), "https://lists.example/two.txt".into()));
        s.save(&p.settings).unwrap();
        assert_eq!(Settings::load(&p.settings), s);
        let all = sources(&s.own, &s.extras);
        assert_eq!(all.len(), default_sources().len() + 2);
        // Cookie notices, turned on: its list fetched with the others, kept.
        s.extras.insert("cookie-notices".into());
        s.save(&p.settings).unwrap();
        assert_eq!(Settings::load(&p.settings), s);
        let all = sources(&s.own, &s.extras);
        assert!(all.iter().any(|x| x.id == "easylist-cookie"));
        assert_eq!(all.len(), default_sources().len() + 3);
        assert_eq!(all.last().unwrap().id, own_id("https://lists.example/two.txt"));
        assert_eq!(name_for("https://lists.example/x/y.txt"), "lists.example");
        assert!(address_allowed("https://lists.example/a.txt"));
        assert!(!address_allowed("http://lists.example/a.txt"));
        assert!(!address_allowed("https://"));
        assert!(!address_allowed("https://a.example/x y"));
        // Only the person's own filters: they alone are made into filters.
        let down = |_: &str, _: &[(String, String)], _: usize| Err("offline".to_string());
        let r = refresh(&src(), "||mine.example^\n! a comment\n", &p, 1000, false, &down);
        assert_eq!(r.mine, 1);
        assert!(r.compiled.is_some());
        let _ = std::fs::remove_dir_all(p.lists.parent().unwrap());
    }

    #[test]
    fn the_social_list_is_carried_whole() {
        let l = vergence_filter::parse(SOCIAL);
        assert!(l.filters > 40);
        assert_eq!(l.carried(), l.filters, "not carried: {:?}", l.not_carried);
    }

    #[test]
    fn the_collapse_script_quotes_what_it_is_given() {
        assert_eq!(
            js_string("https://a.example/x?b=\"1\"\n</script>"),
            r#""https://a.example/x?b=\"1\"\u000a\u003c/script>""#
        );
        let s = collapse_script(&["https://ads.example/b.png".into(), "https://t.example/\\".into()]);
        assert!(s.ends_with(r#"(["https://ads.example/b.png","https://t.example/\\"]);"#), "{s}");
        assert!(s.contains("querySelectorAll('img,iframe,frame,embed,object,video,audio,source')"));
    }

    #[test]
    fn only_https() {
        assert!(fetch("http://lists.example/a.txt", &[], MAX_LIST).unwrap_err().contains("HTTPS"));
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn under_is_by_whole_labels() {
        assert!(under("example.org", "example.org"));
        assert!(under("a.b.example.org", "example.org"));
        assert!(!under("badexample.org", "example.org"));
        assert!(!under("example.org", ""));
    }

    #[test]
    fn site_data_settings_are_kept() {
        let dir = std::env::temp_dir().join(format!("vergence-web-sitedata-{}", std::process::id()));
        let path = dir.join("protection");
        let mut s = Settings { data_default: Keep::Forget, ..Default::default() };
        s.data_sites.insert("mail.example.org".into(), Keep::Keep);
        s.data_sites.insert("news.example".into(), Keep::UntilQuit);
        s.permissions.insert(("maps.example".into(), "geolocation".into()), true);
        s.permissions.insert(("spam.example".into(), "notifications".into()), false);
        s.autoplay.insert("video.example".into());
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unknown_permission_kinds_and_answers_are_dropped() {
        let dir = std::env::temp_dir().join(format!("vergence-web-perm-{}", std::process::id()));
        let path = dir.join("protection");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &path,
            "permission a.example teleport allow\npermission a.example camera maybe\ndata b.example sometimes\n",
        )
        .unwrap();
        let s = Settings::load(&path);
        assert!(s.permissions.is_empty());
        assert!(s.data_sites.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn autoplay_is_by_site_and_below() {
        let mut s = Settings::default();
        s.autoplay.insert("video.example".into());
        assert!(s.autoplay_for("www.video.example"));
        assert!(!s.autoplay_for("news.example"));
        assert!(!s.autoplay_for("badvideo.example"));
    }

    #[test]
    fn the_nearest_site_setting_wins() {
        let mut s = Settings::default();
        s.data_sites.insert("example.org".into(), Keep::Forget);
        s.data_sites.insert("mail.example.org".into(), Keep::Keep);
        assert_eq!(s.keep_for("www.example.org"), Keep::Forget);
        assert_eq!(s.keep_for("inbox.mail.example.org"), Keep::Keep);
        assert_eq!(s.keep_for("other.example"), Keep::Keep);
        s.data_default = Keep::UntilQuit;
        assert_eq!(s.keep_for("other.example"), Keep::UntilQuit);
    }

    #[test]
    fn a_site_is_forgotten_only_when_its_last_page_is_gone() {
        let mut s = Settings::default();
        s.data_sites.insert("shop.example".into(), Keep::Forget);
        let records = names(&["shop.example", "news.example"]);
        // Its page closed, none left: forgotten.
        assert_eq!(s.forget_on_leave(&records, &names(&["www.shop.example"]), &[]), vec![0]);
        // Another of its pages still open: kept for now.
        assert!(s.forget_on_leave(&records, &names(&["www.shop.example"]), &names(&["cart.shop.example"])).is_empty());
        // A site that is kept: never.
        assert!(s.forget_on_leave(&records, &names(&["news.example"]), &[]).is_empty());
    }

    #[test]
    fn starting_forgets_what_should_not_have_outlived_the_session() {
        let mut s = Settings::default();
        s.data_sites.insert("a.example".into(), Keep::Forget);
        s.data_sites.insert("b.example".into(), Keep::UntilQuit);
        let records = names(&["a.example", "b.example", "c.example"]);
        assert_eq!(s.forget_at_start(&records, false), vec![0]);
        assert_eq!(s.forget_at_start(&records, true), vec![0, 1]);
    }

    #[test]
    fn a_sites_records_are_its_domain_and_below() {
        let records = names(&["example.org", "cdn.example.org", "example.com"]);
        assert_eq!(records_of(&records, "mail.example.org"), vec![0]);
        assert_eq!(records_of(&records, "example.org"), vec![0, 1]);
    }
}
