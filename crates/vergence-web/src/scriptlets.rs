//! Protection's scriptlets in pages (Protection milestone 2): the filter
//! lists' scriptlet rules, grouped by the sites they run on
//! (vergence_filter::scriptlet::groups), made into WebKit user scripts that
//! run in each page's own world at document start, in every frame whose
//! address is on one of the group's sites. Each script carries only the
//! scriptlets its calls need, from scriptlets.js (our own; see its head).
//!
//! All the lists' scripts together are about 15 MB, too much for every web
//! process to hold: as each page starts loading ([`for_page`]), its view's
//! content manager is given only the groups for the page's site and those
//! for every site, so a frame from another site gets those, not its own.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CString, c_char};

use vergence_filter::scriptlet::Group;

use crate::ffi::{self, GPointer};
use crate::platform::lib;

/// The scriptlets' source: helpers, then one section per scriptlet.
const SOURCE: &str = include_str!("scriptlets.js");

/// The helpers' section and each scriptlet's, by name: each runs from its
/// marker line to the next (the file's head, before the first, is left out).
fn sections() -> (String, Vec<(String, String)>) {
    let mut helpers = String::new();
    let mut out: Vec<(String, String)> = Vec::new();
    // Where lines go now: nowhere, the helpers, or the last scriptlet.
    enum To {
        Nowhere,
        Helpers,
        Last,
    }
    let mut to = To::Nowhere;
    for line in SOURCE.lines() {
        if line == "// @helpers" {
            to = To::Helpers;
            continue;
        }
        if let Some(name) = line.strip_prefix("// @scriptlet ") {
            out.push((name.trim().to_string(), String::new()));
            to = To::Last;
            continue;
        }
        let into = match to {
            To::Nowhere => continue,
            To::Helpers => &mut helpers,
            To::Last => match out.last_mut() {
                Some(l) => &mut l.1,
                None => continue,
            },
        };
        into.push_str(line);
        into.push('\n');
    }
    (helpers, out)
}

/// Whether scriptlets.js has a scriptlet of this name.
pub fn has(name: &str) -> bool {
    sections().1.iter().any(|(n, _)| *n == name)
}

/// A JavaScript string literal of `s`.
fn js(s: &str) -> String {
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

/// The script for a group: its scriptlets' sections and its calls, each call
/// caught so one failing never stops the others or the page.
pub fn source(group: &Group) -> String {
    let (helpers, all) = sections();
    let mut out = String::from("(function(){'use strict';\n");
    out.push_str(if crate::debugging() { "const DEBUG=true;\n" } else { "const DEBUG=false;\n" });
    out.push_str(&helpers);
    let mut used: Vec<&str> = Vec::new();
    for (name, _) in &group.calls {
        if !used.contains(&name.as_str()) {
            used.push(name);
        }
    }
    for name in &used {
        if let Some((_, body)) = all.iter().find(|(n, _)| n == name) {
            out.push_str(body);
        }
    }
    // Lab only: VERGENCE_SCRIPTLETS_ONLY=a,b runs just those (`none`: none),
    // to find which one a site's trouble comes from.
    let only = std::env::var("VERGENCE_SCRIPTLETS_ONLY").ok();
    for (name, args) in &group.calls {
        if only.as_ref().is_some_and(|o| !o.split(',').any(|n| n == name)) {
            continue;
        }
        let args: Vec<String> = args.iter().map(|a| js(a)).collect();
        out.push_str(&format!(
            "try{{if(S[{n}]){{S[{n}]({a});note('ran',{n},location.hostname);}}}}catch(e){{note('failed',{n},String(e));}}\n",
            n = js(name),
            a = args.join(",")
        ));
    }
    out.push_str("})();\n");
    out
}

/// The address patterns WebKit takes for sites and what is under them.
fn patterns(sites: &[String]) -> Vec<CString> {
    sites
        .iter()
        .flat_map(|s| [format!("http://*.{s}/*"), format!("https://*.{s}/*")])
        .filter_map(|p| CString::new(p).ok())
        .collect()
}

/// What decides a page's scriptlets: the groups, the scripts made of them so
/// far, whether Protection is on and where it is off, and the views whose
/// content managers are ours.
#[derive(Default)]
struct Table {
    groups: Vec<Group>,
    made: HashMap<usize, Script>,
    on: bool,
    sites_off: Vec<String>,
    /// A web view (its id) and its content manager.
    views: HashMap<usize, GPointer>,
    /// Debugging's watcher script, once made.
    watcher: Option<Script>,
    /// The media watcher (every page of a view of ours), once made.
    media: Option<Script>,
}

/// The world our media watcher runs in: it sees the page's elements, the
/// page cannot see it or post to its handler.
const MEDIA_WORLD: &str = "vergence";
/// The handler it posts to.
const MEDIA_HANDLER: &str = "vergenceMedia";

/// Posts `type\nplayable\nsrc` when a video or sound cannot play its source:
/// the element's own error (MEDIA_ERR_SRC_NOT_SUPPORTED), or its last
/// <source> failing with nothing left to try. `playable` (1 or 0): whether
/// the engine says it plays that type, or the one the file's ending suggests.
const MEDIA_WATCHER: &str = r#"(function(){
const guess=(type,src)=>{if(type)return type;const p=String(src||'').split(/[?#]/)[0].toLowerCase();
if(/\.(mp4|m4v|mov)$/.test(p))return 'video/mp4; codecs="avc1.42E01E"';
if(/\.webm$/.test(p))return 'video/webm; codecs="vp9"';
if(/\.(m4a|aac)$/.test(p))return 'audio/mp4; codecs="mp4a.40.2"';return ''};
const post=(el,type,src)=>{const g=guess(type,src);let can='';try{can=g?el.canPlayType(g):''}catch(e){}
try{window.webkit.messageHandlers.vergenceMedia.postMessage(String(type||'')+'\n'+(can?'1':'0')+'\n'+String(src||''))}catch(e){}};
const seen=new WeakSet();
document.addEventListener('error',e=>{const t=e.target;
if(t instanceof HTMLMediaElement){if(t.error&&t.error.code===4&&!seen.has(t)){seen.add(t);post(t,t.getAttribute('type'),t.currentSrc||t.src)}return}
if(t instanceof HTMLSourceElement){const m=t.parentElement;if(!(m instanceof HTMLMediaElement))return;
setTimeout(()=>{if(m.networkState===3&&!seen.has(m)){seen.add(m);post(m,t.type,t.src)}},0)}},true);
})();"#;

/// Debugging only (VERGENCE_WEB_DEBUG=1): every response not OK, and every
/// media element's error, on the page's console.
const WATCHER: &str = r#"(function(){
const say=(...a)=>{try{console.log('[vergence watch]',...a)}catch(e){}};
const f=window.fetch;window.fetch=function(r,i){const u=r instanceof Request?r.url:String(r);
return f.apply(this,arguments).then(x=>{if(!x.ok)say('fetch',x.status,u.slice(0,160));return x},e=>{say('fetch failed',u.slice(0,160),String(e));throw e})};
const o=XMLHttpRequest.prototype.open;XMLHttpRequest.prototype.open=function(m,u){this.addEventListener('loadend',()=>{if(this.status<200||this.status>299)say('xhr',this.status,String(u).slice(0,160))});return o.apply(this,arguments)};
document.addEventListener('error',e=>{const t=e.target;if(t&&t.error&&(t.tagName==='VIDEO'||t.tagName==='AUDIO'))say('media error',t.error.code,t.error.message)},true);
document.addEventListener('stalled',e=>say('media stalled',e.target.tagName),true);
document.addEventListener('waiting',e=>say('media waiting',e.target.tagName,e.target.currentTime),true);
})();"#;

thread_local! {
    static TABLE: RefCell<Table> = RefCell::new(Table::default());
}

/// The lists' scriptlets, from now on (pages get them as they next load).
pub fn set_groups(groups: Vec<Group>) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        t.groups = groups;
        t.made.clear();
    });
}

/// Whether Protection is on, and the sites it is off for.
pub fn set_policy(on: bool, sites_off: Vec<String>) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        t.on = on;
        t.sites_off = sites_off;
    });
}

/// A view whose content manager is ours (`manager`), or no longer (None).
/// Ours: the media watcher's handler registered there, its messages told
/// as Change::MediaUnsupported for the view.
pub fn manage(web: usize, manager: Option<GPointer>) {
    if let Some(m) = manager {
        crate::page::watch_media(m, web, MEDIA_HANDLER, MEDIA_WORLD);
    }
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        match manager {
            Some(m) => t.views.insert(web, m),
            None => t.views.remove(&web),
        };
    });
}

/// Whether `host` is `site` or under it.
fn under(host: &str, site: &str) -> bool {
    host == site || host.strip_suffix(site).is_some_and(|h| h.ends_with('.'))
}

/// A page of view `web` starts loading `uri`: its content manager given the
/// scripts of the groups for the page's site and for every site; none when
/// Protection is off, or off for the site.
pub fn for_page(web: usize, uri: &str) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        let Some(&manager) = t.views.get(&web) else { return };
        // SAFETY: a manager a live view holds (manage(web, None) at its close).
        unsafe { (lib().webkit_user_content_manager_remove_all_scripts)(manager) };
        // The media watcher, in every page of ours, whatever Protection does.
        if t.media.is_none() {
            t.media = Script::for_world(MEDIA_WATCHER, MEDIA_WORLD);
        }
        if let Some(m) = &t.media {
            // SAFETY: both alive; WebKit keeps its own reference.
            unsafe { (lib().webkit_user_content_manager_add_script)(manager, m.raw()) };
        }
        // Debugging: a watcher in every page, whatever Protection does.
        if crate::debugging() {
            if t.watcher.is_none() {
                t.watcher = Script::from_source(WATCHER, &[], &[]);
            }
            if let Some(w) = &t.watcher {
                // SAFETY: both alive; WebKit keeps its own reference.
                unsafe { (lib().webkit_user_content_manager_add_script)(manager, w.raw()) };
            }
        }
        let host = crate::protection::host_of(uri);
        if !t.on || host.is_empty() || t.sites_off.iter().any(|s| under(&host, s)) {
            return;
        }
        let picked: Vec<usize> = (0..t.groups.len())
            .filter(|&i| {
                let g = &t.groups[i];
                (g.allow.is_empty() || g.allow.iter().any(|a| under(&host, a)))
                    && !g.block.iter().any(|b| under(&host, b))
            })
            .collect();
        for i in picked {
            if !t.made.contains_key(&i) {
                let Some(s) = Script::new(&t.groups[i]) else { continue };
                t.made.insert(i, s);
            }
            if let Some(s) = t.made.get(&i) {
                // SAFETY: both alive; WebKit keeps its own reference.
                unsafe { (lib().webkit_user_content_manager_add_script)(manager, s.raw()) };
            }
        }
    });
}

/// A WebKit user script (a reference of ours).
pub struct Script(GPointer);

impl Script {
    /// The group's script, at document start in every frame on its sites.
    pub fn new(group: &Group) -> Option<Script> {
        Script::from_source(&source(group), &group.allow, &group.block)
    }

    /// A script of this source in a world of its own (`world`), at document
    /// start in every frame of every site.
    fn for_world(source: &str, world: &str) -> Option<Script> {
        let (src, w) = (CString::new(source).ok()?, CString::new(world).ok()?);
        // SAFETY: C strings alive for the call (WebKit copies them); NULL lists.
        let s = unsafe {
            (lib().webkit_user_script_new_for_world)(
                src.as_ptr(),
                ffi::USER_CONTENT_INJECT_ALL_FRAMES,
                ffi::USER_SCRIPT_INJECT_AT_DOCUMENT_START,
                w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        (!s.is_null()).then_some(Script(s))
    }

    /// A script of this source, at document start in every frame on the
    /// `allow` sites (none: every site) but the `block` ones.
    fn from_source(source: &str, allow: &[String], block: &[String]) -> Option<Script> {
        let src = CString::new(source).ok()?;
        let allow = patterns(allow);
        let block = patterns(block);
        let list = |v: &[CString]| -> Vec<*const c_char> {
            v.iter().map(|c| c.as_ptr()).chain(std::iter::once(std::ptr::null())).collect()
        };
        let (allow_ptrs, block_ptrs) = (list(&allow), list(&block));
        // SAFETY: C strings and NULL-terminated arrays alive for the call
        // (WebKit copies them); a NULL list means every address.
        let s = unsafe {
            (lib().webkit_user_script_new)(
                src.as_ptr(),
                ffi::USER_CONTENT_INJECT_ALL_FRAMES,
                ffi::USER_SCRIPT_INJECT_AT_DOCUMENT_START,
                if allow.is_empty() { std::ptr::null() } else { allow_ptrs.as_ptr() },
                if block.is_empty() { std::ptr::null() } else { block_ptrs.as_ptr() },
            )
        };
        (!s.is_null()).then_some(Script(s))
    }

    pub(crate) fn raw(&self) -> GPointer {
        self.0
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        // SAFETY: the reference user_script_new gave.
        unsafe { (lib().webkit_user_script_unref)(self.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_the_filter_crate_carries_is_written() {
        // The names vergence-filter takes must each have a section here.
        for name in [
            "set-constant",
            "abort-on-property-read",
            "abort-on-property-write",
            "abort-current-script",
            "addEventListener-defuser",
            "no-setTimeout-if",
            "no-setInterval-if",
            "no-window-open-if",
            "no-fetch-if",
            "no-xhr-if",
            "json-prune",
            "json-prune-fetch-response",
            "json-prune-xhr-response",
            "trusted-replace-fetch-response",
            "trusted-replace-xhr-response",
            "trusted-prevent-dom-bypass",
            "remove-node-text",
            "set-local-storage-item",
            "remove-cookie",
            "href-sanitizer",
            "nano-setTimeout-booster",
            "nano-setInterval-booster",
            "nowebrtc",
            "no-requestAnimationFrame-if",
            "noeval",
            "remove-attr",
            "remove-class",
        ] {
            assert!(has(name), "scriptlets.js lacks {name}");
            assert_eq!(vergence_filter::scriptlet::canonical(name), Some(name), "{name} is not carried");
        }
    }

    #[test]
    fn a_script_carries_only_what_it_calls() {
        let g = Group {
            allow: vec!["example.org".into()],
            block: vec![],
            calls: vec![("set-constant".into(), vec!["a.b".into(), "undefined".into()])],
        };
        let s = source(&g);
        assert!(s.contains("S['set-constant']"));
        assert!(!s.contains("S['json-prune']"));
        assert!(s.contains(r#"S["set-constant"]("a.b","undefined")"#));
        assert!(s.starts_with("(function(){'use strict';"));
    }

    #[test]
    fn arguments_are_quoted_safely() {
        let g = Group { allow: vec![], block: vec![], calls: vec![("noeval".into(), vec!["\"</script>\\".into()])] };
        assert!(source(&g).contains(r#"("\"\u003c/script>\\")"#));
    }

    #[test]
    fn site_patterns_cover_both_schemes() {
        let p: Vec<String> =
            patterns(&["example.org".into()]).iter().map(|c| c.to_string_lossy().into_owned()).collect();
        assert_eq!(p, vec!["http://*.example.org/*", "https://*.example.org/*"]);
    }
}

/// The real lists' scripts (`VERGENCE_REAL_LISTS`): how much text WebKit
/// would hold. Run by hand: `cargo test -p vergence-web -- --ignored`.
#[cfg(test)]
mod real {
    #[test]
    #[ignore]
    fn real_size() {
        let Ok(dir) = std::env::var("VERGENCE_REAL_LISTS") else { return };
        let mut lists = Vec::new();
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".txt") {
                lists.push(vergence_filter::parse_with(
                    &std::fs::read_to_string(e.path()).unwrap(),
                    name.starts_with("ublock-"),
                ));
            }
        }
        let refs: Vec<_> = lists.iter().collect();
        let groups = vergence_filter::scriptlet::groups(&refs);
        let total: usize = groups.iter().map(|g| super::source(g).len()).sum();
        let generic = groups.iter().filter(|g| g.allow.is_empty()).count();
        println!(
            "groups {} (generic {generic}); script text {} KB; helpers {} KB",
            groups.len(),
            total / 1024,
            super::sections().0.len() / 1024
        );
    }
}
