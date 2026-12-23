//! Protection's scriptlets in pages (Protection milestone 2): the filter
//! lists' scriptlet rules, grouped by the sites they run on
//! (vergence_filter::scriptlet::groups), made into WebKit user scripts that
//! run in each page's own world at document start, in every frame whose
//! address is on one of the group's sites. Each script carries only the
//! scriptlets its calls need, from scriptlets.js (our own; see its head).
//!
//! All the lists' scripts together are about 15 MB, too much for every web
//! process to hold: a view's content manager is given the groups for a site
//! when WebKit asks whether it may go there ([`ahead_of`], for the page and
//! each frame), and trimmed to the page's own site once it has loaded
//! ([`loaded`]).
//!
//! Protection's element hiding for named sites (vergence_filter::styles)
//! goes the same way, as user style sheets: a view holds the sheets of the
//! sites it is going to, then of the page's own once it has loaded.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CString, c_char};

use vergence_filter::generic::Generic;
use vergence_filter::scriptlet::Group;
use vergence_filter::styles::Style;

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
    /// A web view (its id) and its content manager, a reference held while
    /// it is here (so no call below can reach a manager already freed, even
    /// if a view went without saying so).
    views: HashMap<usize, GPointer>,
    /// Debugging's watcher script, once made.
    watcher: Option<Script>,
    /// The media watcher (every page of a view of ours), once made.
    media: Option<Script>,
    /// The early look at a page's color (color.rs), once made.
    color: Option<Script>,
    /// What each view's content manager holds now: group indices, and the
    /// watchers (usize::MAX - 1, - 2, - 3).
    added: HashMap<usize, std::collections::HashSet<usize>>,
    /// The element hiding for named sites, by site.
    styles: Vec<Style>,
    /// Indices into `styles` by site.
    by_site: HashMap<String, Vec<usize>>,
    /// The sheets made of them so far.
    sheets: HashMap<usize, Sheet>,
    /// The style indices each view's content manager holds now (usize::MAX:
    /// its generic sheets).
    styled: HashMap<usize, std::collections::HashSet<usize>>,
    /// The generic element hiding, by the names a page has.
    generic: Generic,
    /// The script that tells a page's names, once made.
    names: Option<Script>,
    /// The generic selectors each view's page was given, by frame site.
    given: HashMap<usize, HashMap<String, std::collections::HashSet<u32>>>,
    /// The generic sheets made for each view's page, kept to be put back
    /// when its content manager is emptied at the end of a load.
    generic_sheets: HashMap<usize, Vec<Sheet>>,
}

/// Every style sheet of view `web` taken out (its manager `manager`).
fn unstyle(t: &mut Table, web: usize, manager: GPointer) {
    if t.styled.get(&web).is_some_and(|s| !s.is_empty()) {
        // SAFETY: a manager a live view holds (manage(web, None) at its close).
        unsafe { (lib().webkit_user_content_manager_remove_all_style_sheets)(manager) };
    }
    t.styled.insert(web, Default::default());
}

/// The element hiding for named sites, from now on (pages get it as they
/// next load).
pub fn set_styles(styles: Vec<Style>) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        let mut by_site: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, s) in styles.iter().enumerate() {
            by_site.entry(s.site.clone()).or_default().push(i);
        }
        t.styles = styles;
        t.by_site = by_site;
        t.sheets.clear();
        let views: Vec<(usize, GPointer)> = t.views.iter().map(|(w, m)| (*w, *m)).collect();
        for (web, manager) in views {
            unstyle(&mut t, web, manager);
        }
    });
}

/// The generic element hiding from now on (pages get it as they next load).
pub fn set_generic(generic: Generic) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        t.generic = generic;
        t.given.clear();
        t.generic_sheets.clear();
        let views: Vec<(usize, GPointer)> = t.views.iter().map(|(w, m)| (*w, *m)).collect();
        for (web, manager) in views {
            unstyle(&mut t, web, manager);
        }
    });
}

/// View `web` committed to a new page: what the last page was given goes.
/// Its sheets stay in the content manager until the load ends (`loaded`
/// empties it), each kept to its frame's site.
pub fn committed(web: usize) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        t.given.remove(&web);
        t.generic_sheets.remove(&web);
    });
}

/// A frame of view `web`'s page, on `host`, has elements with these class
/// and id names (`.name`, `#name`; the first message of a frame may name
/// none): the generic selectors that need them, and on its first message
/// those every page is given, added as a sheet for that site's frames.
pub fn names(web: usize, host: &str, names: &[&str]) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        let t = &mut *t;
        if !t.on || host.is_empty() || t.sites_off.iter().any(|s| under(host, s)) || t.generic.off_for(host) {
            return;
        }
        let Some(&manager) = t.views.get(&web) else { return };
        let given = t.given.entry(web).or_default();
        // A page's frames on many sites: the first 64 sites only.
        if !given.contains_key(host) && given.len() >= 64 {
            return;
        }
        let first = !given.contains_key(host);
        let had = given.entry(host.to_string()).or_default();
        let mut pick: Vec<u32> = Vec::new();
        if first {
            pick.extend(t.generic.always.iter().copied());
        }
        for n in names {
            if let Some(v) = t.generic.keys.get(*n) {
                pick.extend(v.iter().copied());
            }
        }
        pick.retain(|i| had.insert(*i));
        let pick = t.generic.for_host(host, pick);
        if pick.is_empty() {
            return;
        }
        let Some(sheet) = Sheet::of(&t.generic.sheet(&pick), &[host.to_string()], &[]) else { return };
        // SAFETY: both alive; WebKit keeps its own reference.
        unsafe { (lib().webkit_user_content_manager_add_style_sheet)(manager, sheet.0) };
        t.generic_sheets.entry(web).or_default().push(sheet);
        t.styled.entry(web).or_default().insert(usize::MAX);
    });
}

/// The handler our names watcher posts to (in MEDIA_WORLD).
const NAMES_HANDLER: &str = "vergenceNames";

/// The names watcher: each frame tells its elements' class and id names as
/// they appear (batched, each name once), and once at its start with none,
/// in our world, where the page cannot see it or post to its handler.
const NAMES_WATCHER: &str = r##"(function () {
    if (window.__vergenceNames) return;
    window.__vergenceNames = true;
    var h = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.vergenceNames;
    if (!h) return;
    var seen = new Set(), pending = [], queued = false, first = true;
    function name(n) { if (n.length > 1 && n.length <= 128 && !seen.has(n)) { seen.add(n); pending.push(n); } }
    function look(e) {
        if (e.id) name("#" + e.id);
        var c = e.classList;
        if (c) for (var i = 0; i < c.length; i++) name("." + c[i]);
    }
    function walk(e) {
        if (!e || e.nodeType !== 1) return;
        look(e);
        var all = e.getElementsByTagName("*");
        for (var i = 0; i < all.length; i++) look(all[i]);
    }
    function send() {
        queued = false;
        if (!pending.length && !first) return;
        first = false;
        h.postMessage(location.hostname + "\n" + pending.splice(0, 4096).join("\n"));
        if (pending.length) soon();
    }
    function soon() { if (!queued) { queued = true; setTimeout(send, 0); } }
    new MutationObserver(function (ms) {
        for (var i = 0; i < ms.length; i++) {
            var m = ms[i];
            if (m.type === "attributes") look(m.target);
            else for (var j = 0; j < m.addedNodes.length; j++) walk(m.addedNodes[j]);
        }
        soon();
    }).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "id"] });
    if (document.documentElement) walk(document.documentElement);
    soon();
})();"##;

/// The world our media watcher runs in: it sees the page's elements, the
/// page cannot see it or post to its handler.
const MEDIA_WORLD: &str = "vergence";
/// The handler it posts to.
const MEDIA_HANDLER: &str = "vergenceMedia";
/// The handler our watcher (watches.rs) posts to, in the same world.
pub const WATCH_HANDLER: &str = "vergenceWatch";

/// Posts `type\nplayable\nsrc` when a video or sound cannot play its source:
/// (and, on a right click, `\u{1}frame\n<address>\n<title>` from the frame
/// clicked in, both empty for the page's own: the program's menu offers what
/// is done with a frame);
/// the element's own error (MEDIA_ERR_SRC_NOT_SUPPORTED), or its last
/// <source> failing with nothing left to try. `playable` (1 or 0): whether
/// the engine says it plays that type, or the one the file's ending suggests.
/// And `\u{1}media\n<frame>\n<video><sound>` (each 1 or 0) when what this
/// frame plays changes: a video that is watched (playing with its sound on,
/// at least 200 by 112 points or the whole screen), and any sound heard (a
/// video or sound playing, not muted): the screens, or the machine alone,
/// are kept awake while they play. WebKit's own "playing audio" counts a
/// muted loop too.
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
const top=window===window.top;
const frame=Math.random().toString(36).slice(2);let said='00';const playing=new Set();
const heard=m=>!m.paused&&!m.ended&&!m.muted&&m.volume>0;
const watched=v=>{if(!(v instanceof HTMLVideoElement)||!heard(v))return false;
if(document.fullscreenElement&&document.fullscreenElement.contains(v))return true;
const r=v.getBoundingClientRect();return r.width>=200&&r.height>=112};
const tell=now=>{if(now===said)return;said=now;try{window.webkit.messageHandlers.vergenceMedia.postMessage('\x01media\n'+frame+'\n'+now)}catch(e){}};
const look=e=>{const m=e.target;if(!(m instanceof HTMLMediaElement))return;
if(heard(m))playing.add(m);else playing.delete(m);
for(const p of playing)if(!p.isConnected||!heard(p))playing.delete(p);
let video=false;for(const p of playing)if(watched(p))video=true;
tell((video?'1':'0')+(playing.size>0?'1':'0'))};
for(const k of['playing','play','pause','ended','emptied','volumechange','resize'])document.addEventListener(k,look,true);
window.addEventListener('pagehide',()=>tell('00'));
document.addEventListener('contextmenu',()=>{try{const h=window.webkit.messageHandlers.vergenceMedia;
let s='';try{s=String(window.getSelection()||'').slice(0,1000)}catch(e){}
if(s)h.postMessage('\u0001selected\n'+s);
h.postMessage('\u0001frame\n'+(top?'':String(location.href))+'\n'+(top?'':String(document.title||'')))}catch(e){}},true);
})();"#;

/// Posts `\u{1}drag\n<address>\n<words>` to the media watcher's handler when a
/// link (or a picture in one) is pulled away. WebKit starts and ends the drag
/// inside the page, so a page can refuse it and the release is no click, but
/// has no way of its own to take it outside. Read once the page's own
/// listeners have run: they may refuse the drag, or change the link.
const LINK_WATCHER: &str = r#"(function(){
window.addEventListener('dragstart',e=>{if(!e.isTrusted)return;
const path=e.composedPath(),from=path[0];
const a=path.find(n=>(n instanceof HTMLAnchorElement||n instanceof HTMLAreaElement)&&n.href);
if(!a||(from!==a&&!(from instanceof HTMLImageElement)))return;
setTimeout(()=>{try{if(e.defaultPrevented||!/^https?:/.test(a.href))return;
const one=s=>String(s||'').replace(/\s+/g,' ').trim();const img=a.querySelector('img');
const words=one(a.innerText)||one(a.getAttribute('aria-label'))||one(a.title)||one(img&&img.alt)||one(a.alt);
window.webkit.messageHandlers.vergenceMedia.postMessage('\x01drag\n'+a.href+'\n'+words.slice(0,200))}catch(e){}},0)},true);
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
        // Indices into the old groups mean nothing now: every view's set is
        // taken as empty (its scripts made again as it next loads).
        for set in t.added.values_mut() {
            set.retain(|&i| i >= usize::MAX - 3);
        }
    });
}

/// Whether Protection is on, and the sites it is off for. Changed: every
/// view's scriptlets taken out at once (the watchers kept), so a reload of a
/// site just turned off runs none; the next pages get theirs ahead of them.
pub fn set_policy(on: bool, sites_off: Vec<String>) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        if t.on == on && t.sites_off == sites_off {
            return;
        }
        t.on = on;
        t.sites_off = sites_off;
        let views: Vec<(usize, GPointer)> = t.views.iter().map(|(w, m)| (*w, *m)).collect();
        for (web, manager) in views {
            // SAFETY: a manager a live view holds.
            unsafe { (lib().webkit_user_content_manager_remove_all_scripts)(manager) };
            t.added.insert(web, Default::default());
            unstyle(&mut t, web, manager);
            // The watchers back, and no groups (an empty address names no site).
            add(&mut t, web, "");
        }
    });
}

/// A view whose content manager is ours (`manager`), or no longer (None).
/// Ours: the media watcher's handler registered there, its messages told
/// as Change::MediaUnsupported for the view.
pub fn manage(web: usize, manager: Option<GPointer>) {
    if let Some(m) = manager {
        crate::page::watch_media(m, web, MEDIA_HANDLER, MEDIA_WORLD);
        crate::page::watch_text(m, web, WATCH_HANDLER, MEDIA_WORLD);
        crate::page::watch_color(m, web, crate::color::HANDLER, MEDIA_WORLD);
        crate::page::watch_names(m, web, NAMES_HANDLER, MEDIA_WORLD);
    }
    let gone = TABLE.with(|t| {
        let mut t = t.borrow_mut();
        match manager {
            Some(m) => {
                // SAFETY: the view's manager, alive now; given back when it leaves the table.
                t.views.insert(web, unsafe { (lib().g_object_ref)(m) })
            }
            None => {
                t.added.remove(&web);
                t.styled.remove(&web);
                t.given.remove(&web);
                t.generic_sheets.remove(&web);
                t.views.remove(&web)
            }
        }
    });
    if let Some(old) = gone {
        // SAFETY: the reference taken above when it came in, given back once.
        unsafe { (lib().g_object_unref)(old) };
    }
}

/// Whether `host` is `site` or under it.
fn under(host: &str, site: &str) -> bool {
    host == site || host.strip_suffix(site).is_some_and(|h| h.ends_with('.'))
}

/// View `web` is about to go to `uri` (WebKit asks whether it may): the
/// groups for that site added to its content manager now, before a page
/// process is chosen for it (a new process takes the scripts there are when
/// it starts; any added later can come after the page's own scripts ran).
/// Extra groups are harmless: each runs only on its own sites.
pub fn ahead_of(web: usize, uri: &str) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        // Going where Protection is off: the groups held for the page before
        // let go first (a generic group, or one naming this site too, would
        // run there otherwise), the watchers kept.
        let host = crate::protection::host_of(uri);
        let off = !t.on || t.sites_off.iter().any(|s| under(&host, s));
        if off && t.added.get(&web).is_some_and(|a| a.iter().any(|&i| i < usize::MAX - 3)) {
            let Some(&manager) = t.views.get(&web) else { return };
            // SAFETY: a manager a live view holds (manage(web, None) at its close).
            unsafe { (lib().webkit_user_content_manager_remove_all_scripts)(manager) };
            t.added.insert(web, Default::default());
        }
        if off && let Some(&manager) = t.views.get(&web) {
            unstyle(&mut t, web, manager);
        }
        add(&mut t, web, uri);
    });
}

/// A page of view `web` has loaded `uri`: its content manager keeps only the
/// watchers and the groups for its site (what the next page needs is added
/// ahead of it). Taking scripts out after the page has started is harmless.
pub fn loaded(web: usize, uri: &str) {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        let Some(&manager) = t.views.get(&web) else { return };
        // SAFETY: a manager a live view holds (manage(web, None) at its close).
        unsafe { (lib().webkit_user_content_manager_remove_all_scripts)(manager) };
        t.added.insert(web, Default::default());
        unstyle(&mut t, web, manager);
        add(&mut t, web, uri);
    });
}

/// The watchers and the groups for `uri`'s site, those not there yet, added
/// to view `web`'s content manager; no groups while Protection is off, or
/// off for the site.
fn add(t: &mut Table, web: usize, uri: &str) {
    let Some(&manager) = t.views.get(&web) else { return };
    let put = |s: &Script| {
        // SAFETY: both alive; WebKit keeps its own reference.
        unsafe { (lib().webkit_user_content_manager_add_script)(manager, s.raw()) };
    };
    let added = t.added.entry(web).or_default().clone();
    let mut now = added.clone();
    // The media and link watchers, in every page of ours, whatever Protection does;
    // when debugging, the debug watcher too (marked as usize::MAX - 1 and - 2).
    if !added.contains(&(usize::MAX - 1)) {
        if t.media.is_none() {
            t.media = Script::for_world(&format!("{MEDIA_WATCHER}\n{LINK_WATCHER}"), MEDIA_WORLD);
        }
        if let Some(m) = &t.media {
            put(m);
        }
        now.insert(usize::MAX - 1);
    }
    // The page's color looked at as soon as its markup is in, in its top
    // frame (usize::MAX - 3): a script of the page's own, as the look at its
    // load is not. One the service runs counts as the person's act, and
    // would let a video start by itself with sound.
    if !added.contains(&(usize::MAX - 3)) {
        if t.color.is_none() {
            t.color = Script::top_at_end(&crate::color::script(true), MEDIA_WORLD);
        }
        if let Some(c) = &t.color {
            put(c);
        }
        now.insert(usize::MAX - 3);
    }
    if crate::debugging() && !added.contains(&(usize::MAX - 2)) {
        if t.watcher.is_none() {
            t.watcher = Script::from_source(WATCHER, &[], &[]);
        }
        if let Some(w) = &t.watcher {
            put(w);
        }
        now.insert(usize::MAX - 2);
    }
    let host = crate::protection::host_of(uri);
    if t.on && !host.is_empty() && !t.sites_off.iter().any(|s| under(&host, s)) {
        let picked: Vec<usize> = (0..t.groups.len())
            .filter(|&i| {
                let g = &t.groups[i];
                !added.contains(&i)
                    && (g.allow.is_empty() || g.allow.iter().any(|a| under(&host, a)))
                    && !g.block.iter().any(|b| under(&host, b))
            })
            .collect();
        for i in picked {
            if !t.made.contains_key(&i) {
                let Some(s) = Script::new(&t.groups[i]) else { continue };
                t.made.insert(i, s);
            }
            if let Some(s) = t.made.get(&i) {
                put(s);
                now.insert(i);
            }
        }
        // The hiding for this site and each above it.
        let mut styled = t.styled.get(&web).cloned().unwrap_or_default();
        let mut d = host.as_str();
        loop {
            let picked: Vec<usize> = t.by_site.get(d).into_iter().flatten().copied().collect();
            for i in picked {
                if styled.contains(&i) || t.styles[i].block.iter().any(|b| under(&host, b)) {
                    continue;
                }
                if !t.sheets.contains_key(&i) {
                    let Some(s) = Sheet::new(&t.styles[i]) else { continue };
                    t.sheets.insert(i, s);
                }
                if let Some(s) = t.sheets.get(&i) {
                    // SAFETY: both alive; WebKit keeps its own reference.
                    unsafe { (lib().webkit_user_content_manager_add_style_sheet)(manager, s.0) };
                    styled.insert(i);
                }
            }
            match d.find('.') {
                Some(i) => d = &d[i + 1..],
                None => break,
            }
        }
        // Generic hiding: the names watcher (usize::MAX - 4), and the sheets
        // this page was given put back after its manager was emptied.
        if !t.generic.is_empty() && !t.generic.off_for(&host) {
            if !added.contains(&(usize::MAX - 4)) {
                if t.names.is_none() {
                    t.names = Script::for_world(NAMES_WATCHER, MEDIA_WORLD);
                }
                if let Some(n) = &t.names {
                    put(n);
                    now.insert(usize::MAX - 4);
                }
            }
            if !styled.contains(&usize::MAX) && t.generic_sheets.get(&web).is_some_and(|s| !s.is_empty()) {
                for s in t.generic_sheets.get(&web).into_iter().flatten() {
                    // SAFETY: both alive; WebKit keeps its own reference.
                    unsafe { (lib().webkit_user_content_manager_add_style_sheet)(manager, s.0) };
                }
                styled.insert(usize::MAX);
            }
        }
        t.styled.insert(web, styled);
    }
    t.added.insert(web, now);
}

/// A WebKit user style sheet (a reference of ours).
struct Sheet(GPointer);

impl Sheet {
    /// The style's sheet, in every frame on its site but its blocked ones.
    fn new(style: &Style) -> Option<Sheet> {
        Sheet::of(&style.sheet(), std::slice::from_ref(&style.site), &style.block)
    }

    /// A sheet of `css`, in every frame on the sites `allow` names but those
    /// `block` names.
    fn of(css: &str, allow: &[String], block: &[String]) -> Option<Sheet> {
        let src = CString::new(css).ok()?;
        let allow = patterns(allow);
        let block = patterns(block);
        let list = |v: &[CString]| -> Vec<*const c_char> {
            v.iter().map(|c| c.as_ptr()).chain(std::iter::once(std::ptr::null())).collect()
        };
        let (allow_ptrs, block_ptrs) = (list(&allow), list(&block));
        // SAFETY: C strings and NULL-terminated arrays alive for the call
        // (WebKit copies them); a NULL block list blocks nothing.
        let s = unsafe {
            (lib().webkit_user_style_sheet_new)(
                src.as_ptr(),
                ffi::USER_CONTENT_INJECT_ALL_FRAMES,
                ffi::USER_STYLE_LEVEL_USER,
                allow_ptrs.as_ptr(),
                if block.is_empty() { std::ptr::null() } else { block_ptrs.as_ptr() },
            )
        };
        (!s.is_null()).then_some(Sheet(s))
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: the reference user_style_sheet_new gave.
        unsafe { (lib().webkit_user_style_sheet_unref)(self.0) }
    }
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

    /// A script of this source in world `world`, once the top frame's markup
    /// is in (document end), on every site.
    fn top_at_end(source: &str, world: &str) -> Option<Script> {
        let (src, w) = (CString::new(source).ok()?, CString::new(world).ok()?);
        // SAFETY: C strings alive for the call (WebKit copies them); NULL lists.
        let s = unsafe {
            (lib().webkit_user_script_new_for_world)(
                src.as_ptr(),
                ffi::USER_CONTENT_INJECT_TOP_FRAME,
                ffi::USER_SCRIPT_INJECT_AT_DOCUMENT_END,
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
            "trusted-replace-node-text",
            "trusted-edit-inbound-object",
            "json-edit-fetch-response",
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
