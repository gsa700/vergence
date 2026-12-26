// vweb: a web view from a script (web milestone 2), for trying vergence-web
// and for the checks: the program side of the web protocol, no window of
// its own. It fills another program's region with a page.
//
//   vweb open <token> [url] [--no-scripts] [--trails] (its pages make trails)
//
// The token is a region's (`vnative --region X,Y,W,H --embed-run
// 'vweb open {token} https://example.org'`). vweb connects to the session's
// web service, starting it if none runs, opens a view in the region and
// loads the address. Each line read is a request:
//
//   load <url> | html <markup> | back | forward | reload | stop
//   zoom <level> | inset <points> | close
//   cut | copy | paste | selectall | undo | redo
//   find <text> | findback <text> | findcase <text> | findend
//   choose <index> | answer <ask> yes|no [text] | save <download> <path>
//   protection on|off|status|update | site <name> on|off
//   remember <ask> yes|no (a permission's answer kept for its site)
//   data <site> keep|quit|forget|none | datadefault keep|quit|forget
//   forget <site> | forgetpermission <site> <kind> | sitedata | report
//   trails [words] | resume <trail> | renametrail <trail> <name> | closetrail <trail>
//   watch [part] | watcharea <x> <y> <w> <h> [confirm] | watches | setwatch <watch> hour|day|week on|off | unwatch <watch>
//   checkwatches | seenwatches
//   bookmarks [from] | bookmark <folder> <uri> [name] (folder 0: where the star saves)
//   editbookmark <id> <uri> [name] | movebookmark <id> <folder> <index>
//   rmbookmark <id> | newfolder <parent> <name> | import <bookmarks.html>
//   acceptcert (the certificate the page was last refused for) | forgetcert <host>
//   history [from] [words] | historydays <days> | clearhistory <since> [keepnamed]
//   mute on|off | leavefullscreen | autoplay <site> on|off
//
// What the service says is printed, one line each: "opened", "refused
// <why>", "title <t>", "address <uri>", "progress <0-1> loading|done",
// "history back|- forward|-", "security local|secure|mixed|insecure|broken",
// "hover <uri>", "failed <uri> <why>", "newview <uri> user|script",
// "closerequested", "menu <x> <y> link=<uri> image=<uri> media=<uri>
// editable|- selection|-", "select <x> <y> <w> <h> <n>" then a line per item
// ("  <i> <label> [selected] [disabled] [group]"), "permission <ask> <kind>
// <origin>", "dialog <ask> alert|confirm|prompt|beforeunload <message>",
// "found <n>", "download <n> <uri> <name>", "downloading <n> <0-1>",
// "downloaded <n> <path>|failed <why>|canceled", "protection on|off
// ready|fetching|compiling [error]" then a line per list ("  list <name>
// <carried>/<filters> updated=<secs> [error]"), "site <name> on|off" then
// "data <name> keep|quit|forget [<kind>=allow|deny ...] [autoplay]",
// "sitedata default=<keep>" then "  data <site> <keep>", "  permission
// <site> <kind> allow|deny" and "  autoplay <site>" lines, "fullscreen
// on|off", "playing sound|quiet [muted]", "unsupported damaged|codec <type>
// <src>", "report <days> <total>" then "  blocked <site> <n>" lines,
// "trails <closed> [words]" then "  trail <id> open|closed <last>/<pages> <name>",
// "watching <watch> <part>" or "watching failed <why>", "area <x> <y> <w> <h>
// <part's first line>" or "area failed <why>", "watches <n>" then
// "  watch <id> <every> notify|quiet new|seen <uri> [error=<why>]" lines, and
// "    before <text>" and "    after <text>" for a change, "bookmarks
// <revision> <from>/<total> last=<folder>" then "  folder|mark <id> in
// <parent> <uri> <name>" lines, "bookmarkschanged <revision>", "imported
// <bookmarks> <folders> already=<n> skipped=<n> [error]", "visits <from>
// <n> more|end days=<days>" then "  visit <at> <trail> <uri> <title>" lines,
// "historycleared", "certificate refused <problems> <uri> <fingerprint>
// <subject>", "  certificate <host> <fingerprint>" in sitedata,
// "crashed", "closed". vweb
// ends when the view closes (its region gone, or "close"), or at the end of
// its input.

use std::io::Write;

use vergence_protocol::{
    sock::poll_readable,
    web::{Connection, DialogKind, EditCommand, Every, Keep, Policy, ProtectionState, Security, WebEvent, WebRequest},
};

const VIEW: u32 = 1;

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("open") || args.len() < 2 {
        eprintln!("usage: vweb open <token> [url] [--no-scripts] [--trails]");
        std::process::exit(2);
    }
    let token = args[1].clone();
    let scripts = !args.iter().any(|a| a == "--no-scripts");
    let trails = args.iter().any(|a| a == "--trails");
    let url = args.iter().skip(2).find(|a| !a.starts_with("--")).cloned();

    let mut c = match Connection::open("vweb") {
        Ok(c) => c,
        Err(e) => {
            eprintln!("vweb: {e}");
            std::process::exit(1);
        }
    };
    say(&format!("version {}", c.version));
    let send = |c: &mut Connection, r: WebRequest| {
        if let Err(e) = c.send(&r) {
            eprintln!("vweb: {e}");
            std::process::exit(1);
        }
    };
    send(&mut c, WebRequest::Open { view: VIEW, token, policy: Policy { scripts, trails, ..Policy::default() } });
    if let Some(uri) = url {
        send(&mut c, WebRequest::Load { view: VIEW, uri });
    }

    // Input read so far that does not yet end a line.
    let mut pending: Vec<u8> = Vec::new();
    loop {
        let fds = [Some(c.raw_fd()), Some(0)];
        let Ok(ready) = poll_readable(&fds, None) else { continue };
        if ready[0] {
            match c.read_ready() {
                Ok(true) => {}
                _ => {
                    say("service gone");
                    return;
                }
            }
            while let Ok(Some(e)) = c.try_event() {
                let line = match e {
                    WebEvent::Welcome { version } => format!("version {version}"),
                    WebEvent::Opened { .. } => "opened".into(),
                    WebEvent::Refused { reason, .. } => format!("refused {reason}"),
                    WebEvent::Title { title, .. } => format!("title {title}"),
                    WebEvent::Address { uri, .. } => format!("address {uri}"),
                    WebEvent::Progress { fraction, loading, .. } => {
                        format!("progress {fraction:.2} {}", if loading { "loading" } else { "done" })
                    }
                    WebEvent::History { back, forward, .. } => {
                        format!("history {} {}", if back { "back" } else { "-" }, if forward { "forward" } else { "-" })
                    }
                    WebEvent::HoveredLink { uri, .. } => format!("hover {uri}"),
                    WebEvent::Security { level, .. } => format!(
                        "security {}",
                        match level {
                            Security::Local => "local",
                            Security::Secure => "secure",
                            Security::Mixed => "mixed",
                            Security::Insecure => "insecure",
                            Security::Broken => "broken",
                        }
                    ),
                    WebEvent::LoadFailed { uri, message, .. } => format!("failed {uri} {message}"),
                    WebEvent::NewViewRequested { uri, user, behind, .. } => {
                        format!(
                            "newview {uri} {}{}",
                            if user { "user" } else { "script" },
                            if behind { " behind" } else { "" }
                        )
                    }
                    WebEvent::CloseRequested { .. } => "closerequested".into(),
                    WebEvent::ContextMenu { x, y, link, image, media, editable, selection, .. } => format!(
                        "menu {x:.0} {y:.0} link={link} image={image} media={media} {} {}",
                        if editable { "editable" } else { "-" },
                        if selection { "selection" } else { "-" }
                    ),
                    WebEvent::SelectList { x, y, width, height, items, .. } => {
                        let mut l = format!("select {x:.0} {y:.0} {width:.0} {height:.0} {}", items.len());
                        for (i, it) in items.iter().enumerate() {
                            l.push_str(&format!(
                                "\n  {i} {}{}{}{}",
                                it.label,
                                if it.selected { " [selected]" } else { "" },
                                if it.enabled { "" } else { " [disabled]" },
                                if it.group_label { " [group]" } else { "" }
                            ));
                        }
                        l
                    }
                    WebEvent::PermissionRequested { ask, kind, origin, .. } => {
                        format!("permission {ask} {kind} {origin}")
                    }
                    WebEvent::ScriptDialog { ask, kind, message, .. } => format!(
                        "dialog {ask} {} {message}",
                        match kind {
                            DialogKind::Alert => "alert",
                            DialogKind::Confirm => "confirm",
                            DialogKind::Prompt => "prompt",
                            DialogKind::BeforeUnload => "beforeunload",
                        }
                    ),
                    WebEvent::Found { matches, .. } => format!("found {matches}"),
                    WebEvent::Download { download, uri, name, .. } => format!("download {download} {uri} {name}"),
                    WebEvent::DownloadFailed { mark, error, .. } => {
                        format!("download asked for ({mark}) failed: {error}")
                    }
                    WebEvent::Downloads { downloads, others } => {
                        let mut t =
                            format!("downloads {}{}", downloads.len(), if others { " (another window)" } else { "" });
                        for d in &downloads {
                            t.push_str(&format!(
                                "\n  {} {:?} {} of {} {:?} {:?}",
                                d.id, d.state, d.received, d.total, d.path, d.why
                            ));
                        }
                        t
                    }
                    WebEvent::DownloadProgress { download, fraction } => {
                        format!("downloading {download} {fraction:.2}")
                    }
                    WebEvent::DownloadDone { download, path, error } => {
                        if !path.is_empty() {
                            format!("downloaded {download} {path}")
                        } else if !error.is_empty() {
                            format!("downloaded {download} failed {error}")
                        } else {
                            format!("downloaded {download} canceled")
                        }
                    }
                    WebEvent::Protection { on, state, error, lists, sites_off, own, mine, extras, missing } => {
                        let mut l = format!(
                            "protection {} {}{}",
                            if on { "on" } else { "off" },
                            match state {
                                ProtectionState::Ready => "ready",
                                ProtectionState::Fetching => "fetching",
                                ProtectionState::Compiling => "compiling",
                            },
                            if error.is_empty() { String::new() } else { format!(" {error}") }
                        );
                        for x in lists {
                            l.push_str(&format!(
                                "\n  list {} {}/{} updated={}{}",
                                x.name,
                                x.carried,
                                x.filters,
                                x.updated,
                                if x.error.is_empty() { String::new() } else { format!(" {}", x.error) }
                            ));
                        }
                        for s in sites_off {
                            l.push_str(&format!("\n  off {s}"));
                        }
                        for a in own {
                            l.push_str(&format!("\n  own {a}"));
                        }
                        l.push_str(&format!("\n  mine {mine}"));
                        for x in extras {
                            l.push_str(&format!("\n  extra {x}"));
                        }
                        for (name, n) in missing {
                            l.push_str(&format!("\n  missing {name} {n}"));
                        }
                        l
                    }
                    WebEvent::Blocked { count, .. } => format!("blocked {count}"),
                    WebEvent::Waiting { host, .. } => {
                        if host.is_empty() {
                            "waiting for nothing".to_string()
                        } else {
                            format!("waiting for {host}")
                        }
                    }
                    WebEvent::PageReport { blocked, left_out, .. } => {
                        let mut l = format!("page report {} {}", blocked.len(), left_out.len());
                        for (host, n) in blocked {
                            l.push_str(&format!("\n  blocked {host} {n}"));
                        }
                        for host in left_out {
                            l.push_str(&format!("\n  left out {host}"));
                        }
                        l
                    }
                    WebEvent::MyFilters { text } => {
                        let mut l = "my filters".to_string();
                        for line in text.lines() {
                            l.push_str(&format!("\n  {line}"));
                        }
                        l
                    }
                    WebEvent::Site { site, protection, keep, permissions, autoplay, .. } => {
                        let site = if site.is_empty() { "-".to_string() } else { site };
                        let mut l = format!(
                            "site {site} {}\ndata {site} {}",
                            if protection { "on" } else { "off" },
                            keep_word(keep)
                        );
                        for (kind, allow) in permissions {
                            l.push_str(&format!(" {kind}={}", if allow { "allow" } else { "deny" }));
                        }
                        if autoplay {
                            l.push_str(" autoplay");
                        }
                        l
                    }
                    WebEvent::Fullscreen { on, .. } => format!("fullscreen {}", if on { "on" } else { "off" }),
                    WebEvent::MediaUnsupported { src, kind, playable, .. } => {
                        format!("unsupported {} {kind} {src}", if playable { "damaged" } else { "codec" })
                    }
                    WebEvent::Media { video, sound, .. } => {
                        format!(
                            "media video {} sound {}",
                            if video { "on" } else { "off" },
                            if sound { "on" } else { "off" }
                        )
                    }
                    WebEvent::Playing { audio, muted, .. } => format!(
                        "playing {}{}",
                        if audio { "sound" } else { "quiet" },
                        if muted { " muted" } else { "" }
                    ),
                    WebEvent::SiteData { default, sites, permissions, autoplay, certificates } => {
                        let mut l = format!("sitedata default={}", keep_word(default));
                        for (site, keep) in sites {
                            l.push_str(&format!("\n  data {site} {}", keep_word(keep)));
                        }
                        for p in permissions {
                            l.push_str(&format!(
                                "\n  permission {} {} {}",
                                p.site,
                                p.kind,
                                if p.allow { "allow" } else { "deny" }
                            ));
                        }
                        for site in autoplay {
                            l.push_str(&format!("\n  autoplay {site}"));
                        }
                        for c in certificates {
                            l.push_str(&format!("\n  certificate {} {}", c.host, c.fingerprint));
                        }
                        l
                    }
                    WebEvent::CertificateError { uri, problems, fingerprint, subject, .. } => {
                        format!("certificate refused {problems} {uri} {fingerprint} {subject}")
                    }
                    WebEvent::Certificate { view, subject, issuer, not_after, fingerprint } => {
                        format!("certificate {view} {fingerprint} until {not_after}: {subject} / {issuer}")
                    }
                    WebEvent::KeysIn { view } => format!("keys {view}"),
                    WebEvent::Painted { view } => format!("painted {view}"),
                    WebEvent::Pinch { view, x, y, scale, phase } => {
                        format!("pinch {view} {phase:?} scale {scale:.2} at {x:.0},{y:.0}")
                    }
                    WebEvent::OverMemory { view } => format!("over memory {view}"),
                    WebEvent::Picture { view, part, more } => {
                        format!("picture {view}: {} bytes{}", part.len(), if more { ", more" } else { "" })
                    }
                    WebEvent::SavedState { view, part, more } => {
                        format!("saved state {view}: {} bytes{}", part.len(), if more { ", more" } else { "" })
                    }
                    WebEvent::Memory { used, budget, short, pages } => {
                        format!(
                            "memory {} of {} MB{}, {pages} pages",
                            used >> 20,
                            budget >> 20,
                            if short { " short" } else { "" }
                        )
                    }
                    WebEvent::PageColor { view, hue, saturation, highlight, theme } => {
                        let from = if theme { "theme-color" } else { "page" };
                        format!(
                            "color {view} hue {hue:.0} saturation {saturation:.2} highlight {highlight:.2} ({from})"
                        )
                    }
                    WebEvent::BlockedReport { days, total, sites } => {
                        let mut l = format!("report {days} {total}");
                        for (site, n) in sites {
                            l.push_str(&format!("\n  blocked {site} {n}"));
                        }
                        l
                    }
                    WebEvent::Trails { query, trails, closed } => {
                        let mut l = format!("trails {closed}{}{query}", if query.is_empty() { "" } else { " " });
                        for t in trails {
                            l.push_str(&format!(
                                "\n  trail {} {} {}/{} {}",
                                t.id,
                                if t.closed { "closed" } else { "open" },
                                t.last,
                                t.pages.len(),
                                t.name
                            ));
                        }
                        l
                    }
                    WebEvent::MayUnload { ok, .. } => format!("mayunload {ok}"),
                    WebEvent::Places { back, list, places, more, .. } => {
                        let mut l = format!("places {} {list} {}", if back { "back" } else { "forward" }, places.len());
                        l.push_str(if more { " more" } else { " end" });
                        for (uri, title) in places {
                            l.push_str(&format!("\n  place {uri} {title}"));
                        }
                        l
                    }
                    WebEvent::NoHistory { back, .. } => format!("nohistory {}", if back { "back" } else { "forward" }),
                    WebEvent::Watching { watch, part, error, .. } => {
                        if error.is_empty() {
                            format!("watching {watch} {part}")
                        } else {
                            format!("watching failed {error}")
                        }
                    }
                    WebEvent::AreaFound { x, y, width, height, part, error, .. } => {
                        if error.is_empty() {
                            format!("area {x} {y} {width} {height} {}", part.lines().next().unwrap_or(""))
                        } else {
                            format!("area failed {error}")
                        }
                    }
                    WebEvent::Watches { watches } => {
                        let mut l = format!("watches {}", watches.len());
                        for w in watches {
                            let every = match w.every {
                                Every::Hour => "hour",
                                Every::Day => "day",
                                Every::Week => "week",
                            };
                            l.push_str(&format!(
                                "\n  watch {} {every} {} {} {}",
                                w.id,
                                if w.notify { "notify" } else { "quiet" },
                                if w.seen { "seen" } else { "new" },
                                w.uri
                            ));
                            if !w.error.is_empty() {
                                l.push_str(&format!(" error={}", w.error));
                            }
                            if w.changed > 0 {
                                let one = |s: &str| s.replace('\n', " / ");
                                l.push_str(&format!("\n    before {}\n    after {}", one(&w.before), one(&w.after)));
                            }
                        }
                        l
                    }
                    WebEvent::Bookmarks { revision, total, from, last_folder, items } => {
                        let mut l = format!("bookmarks {revision} {from}/{total} last={last_folder}");
                        for b in items {
                            let kind = if b.folder { "folder" } else { "mark" };
                            l.push_str(&format!("\n  {kind} {} in {} {} {}", b.id, b.parent, b.uri, b.name));
                        }
                        l
                    }
                    WebEvent::BookmarksChanged { revision } => format!("bookmarkschanged {revision}"),
                    WebEvent::Imported { bookmarks, folders, already, skipped, error } => {
                        format!("imported {bookmarks} {folders} already={already} skipped={skipped} {error}")
                    }
                    WebEvent::Visits { from, visits, more, days, .. } => {
                        let end = if more { "more" } else { "end" };
                        let mut l = format!("visits {from} {} {end} days={days}", visits.len());
                        for v in visits {
                            l.push_str(&format!("\n  visit {} {} {} {}", v.at, v.trail, v.uri, v.title));
                        }
                        l
                    }
                    WebEvent::HistoryCleared => "historycleared".into(),
                    WebEvent::PagesRemoved { uri, site } => format!("pagesremoved uri={uri} site={site}"),
                    WebEvent::ClearedSince { since } => format!("clearedsince {since}"),
                    WebEvent::Crashed { .. } => "crashed".into(),
                    WebEvent::Closed { .. } => {
                        say("closed");
                        return;
                    }
                };
                say(&line);
            }
        }
        if ready[1] {
            // Raw reads, not a line reader: a reader's buffer can hold lines
            // that poll will never say are waiting. (Stdin's own buffer is
            // passed by: a read larger than it goes straight to the descriptor.)
            let mut buf = vec![0u8; 65536];
            match std::io::Read::read(&mut std::io::stdin().lock(), &mut buf) {
                Ok(0) | Err(_) => return, // The end of the input: the view goes with the connection.
                Ok(n) => pending.extend_from_slice(&buf[..n]),
            }
            while let Some(i) = pending.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = pending.drain(..=i).collect();
                if let Some(r) = request(&String::from_utf8_lossy(&line)) {
                    send(&mut c, r);
                }
            }
        }
    }
}

/// One line of input as a request (None: nothing to send; said why if wrong).
fn request(line: &str) -> Option<WebRequest> {
    let (word, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
    Some(match word {
        "load" => WebRequest::Load { view: VIEW, uri: rest.into() },
        "html" => WebRequest::LoadHtml { view: VIEW, html: rest.into(), base: "about:blank".into() },
        "back" => WebRequest::Back { view: VIEW },
        "forward" => WebRequest::Forward { view: VIEW },
        "reload" => WebRequest::Reload { view: VIEW },
        "stop" => WebRequest::Stop { view: VIEW },
        "zoom" => match rest.parse() {
            Ok(level) => WebRequest::Zoom { view: VIEW, level, text_only: false },
            Err(_) => {
                say("zoom needs a number");
                return None;
            }
        },
        "close" => WebRequest::Close { view: VIEW },
        "inset" => match rest.parse() {
            Ok(points) => WebRequest::TopInset { view: VIEW, points },
            Err(_) => {
                say("inset needs a number");
                return None;
            }
        },
        "cut" => WebRequest::Edit { view: VIEW, command: EditCommand::Cut },
        "copy" => WebRequest::Edit { view: VIEW, command: EditCommand::Copy },
        "paste" => WebRequest::Edit { view: VIEW, command: EditCommand::Paste },
        "selectall" => WebRequest::Edit { view: VIEW, command: EditCommand::SelectAll },
        "undo" => WebRequest::Edit { view: VIEW, command: EditCommand::Undo },
        "redo" => WebRequest::Edit { view: VIEW, command: EditCommand::Redo },
        "find" | "findback" | "findcase" => WebRequest::Find {
            view: VIEW,
            text: rest.into(),
            case_sensitive: word == "findcase",
            backwards: word == "findback",
        },
        "findend" => WebRequest::Find { view: VIEW, text: String::new(), case_sensitive: false, backwards: false },
        "choose" => WebRequest::Choose { view: VIEW, index: rest.trim().parse().unwrap_or(-1) },
        "protection" => match rest.trim() {
            "on" => WebRequest::SetProtection { on: true },
            "off" => WebRequest::SetProtection { on: false },
            "status" => WebRequest::ProtectionStatus,
            "update" => WebRequest::UpdateLists,
            _ => {
                say("protection on|off|status|update");
                return None;
            }
        },
        "site" => match rest.trim().split_once(' ') {
            Some((site, on @ ("on" | "off"))) => WebRequest::SetSiteProtection { site: site.into(), on: on == "on" },
            _ => {
                say("site <name> on|off");
                return None;
            }
        },
        // A list of one's own: "list add <address> [name]", "list remove <address>".
        "list" => match rest.trim().splitn(3, ' ').collect::<Vec<_>>()[..] {
            ["add", address] => WebRequest::AddList { name: String::new(), address: address.into() },
            ["add", address, name] => WebRequest::AddList { name: name.into(), address: address.into() },
            ["remove", address] => WebRequest::RemoveList { address: address.into() },
            _ => {
                say("list add <address> [name] | list remove <address>");
                return None;
            }
        },
        // My Filters: "filters" prints them, "filters set <a>|<b>" sets them (| between lines).
        "filters" => match rest.trim().split_once(' ') {
            None if rest.trim().is_empty() => WebRequest::MyFilters,
            Some(("set", text)) => WebRequest::SetMyFilters { text: text.replace('|', "\n") },
            _ => {
                say("filters | filters set <filter>|<filter>...");
                return None;
            }
        },
        // A list turned on by name: "extra cookie-notices on".
        "extra" => match rest.trim().split_once(' ') {
            Some((name, on @ ("on" | "off"))) => WebRequest::SetExtra { name: name.into(), on: on == "on" },
            _ => {
                say("extra <name> on|off");
                return None;
            }
        },
        "answer" => {
            let mut f = rest.splitn(3, ' ');
            let ask = f.next().and_then(|a| a.parse().ok()).unwrap_or(0);
            let yes = f.next() == Some("yes");
            WebRequest::Answer { view: VIEW, ask, yes, text: f.next().unwrap_or("").into(), remember: false }
        }
        "remember" => {
            let mut f = rest.split_whitespace();
            let ask = f.next().and_then(|a| a.parse().ok()).unwrap_or(0);
            let yes = f.next() == Some("yes");
            WebRequest::Answer { view: VIEW, ask, yes, text: String::new(), remember: true }
        }
        "data" => {
            let mut f = rest.split_whitespace();
            match (f.next(), f.next().map(|w| (w, keep_of(w)))) {
                (Some(site), Some((_, Some(keep)))) => WebRequest::SetSiteData { site: site.into(), keep: Some(keep) },
                (Some(site), Some(("none", None))) => WebRequest::SetSiteData { site: site.into(), keep: None },
                _ => {
                    say("data <site> keep|quit|forget|none");
                    return None;
                }
            }
        }
        "datadefault" => match keep_of(rest.trim()) {
            Some(keep) => WebRequest::SetDataDefault { keep },
            None => {
                say("datadefault keep|quit|forget");
                return None;
            }
        },
        "forget" => WebRequest::ForgetSite { site: rest.trim().into() },
        "forgetpermission" => match rest.trim().split_once(' ') {
            Some((site, kind)) => WebRequest::ForgetPermission { site: site.into(), kind: kind.trim().into() },
            None => {
                say("forgetpermission <site> <kind>");
                return None;
            }
        },
        "sitedata" => WebRequest::SiteDataStatus,
        "report" => WebRequest::BlockedReport,
        "trails" => WebRequest::Trails { query: rest.trim().into() },
        "resume" => match rest.trim().parse() {
            Ok(trail) => WebRequest::ResumeTrail { view: VIEW, trail },
            Err(_) => {
                say("resume <trail>");
                return None;
            }
        },
        "import" => WebRequest::ImportBookmarks { path: rest.trim().into() },
        "acceptcert" => WebRequest::AcceptCertificate { view: VIEW },
        "forgetcert" => WebRequest::ForgetCertificate { host: rest.trim().into() },
        "history" => {
            let rest = rest.trim();
            let (from, words) = match rest.split_once(' ') {
                Some((n, w)) if n.parse::<u32>().is_ok() => (n.parse().unwrap_or(0), w),
                _ => match rest.parse::<u32>() {
                    Ok(n) => (n, ""),
                    Err(_) => (0, rest),
                },
            };
            WebRequest::Visits { query: words.into(), from }
        }
        "memory" => WebRequest::Memory,
        "historydays" => WebRequest::SetHistoryDays { days: rest.trim().parse().unwrap_or(0) },
        "clearhistory" => {
            let mut f = rest.split_whitespace();
            let since = f.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            WebRequest::ClearHistory { since, keep_named: f.next() == Some("keepnamed") }
        }
        "removepage" => WebRequest::RemovePage { uri: rest.trim().into() },
        "bookmarks" => WebRequest::Bookmarks { from: rest.trim().parse().unwrap_or(0) },
        "bookmark" | "editbookmark" | "movebookmark" | "rmbookmark" | "newfolder" => {
            let mut f = rest.trim().splitn(3, ' ');
            let (a, b, c) = (f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or(""));
            let n = a.parse::<u64>();
            match (word, n) {
                ("bookmark", Ok(folder)) if !b.is_empty() => {
                    WebRequest::AddBookmark { folder, uri: b.into(), name: c.into() }
                }
                ("editbookmark", Ok(id)) => WebRequest::EditBookmark { id, uri: b.into(), name: c.into() },
                ("movebookmark", Ok(id)) => match (b.parse(), c.parse()) {
                    (Ok(folder), Ok(index)) => WebRequest::MoveBookmark { id, folder, index },
                    _ => {
                        say("movebookmark <id> <folder> <index>");
                        return None;
                    }
                },
                ("rmbookmark", Ok(id)) => WebRequest::RemoveBookmark { id },
                ("newfolder", Ok(parent)) => {
                    let name = if c.is_empty() { b.to_string() } else { format!("{b} {c}") };
                    WebRequest::NewFolder { parent, name }
                }
                _ => {
                    say(
                        "bookmark <folder> <uri> [name] | editbookmark <id> <uri> [name] | rmbookmark <id> | newfolder <parent> <name>",
                    );
                    return None;
                }
            }
        }
        "watch" => WebRequest::Watch { view: VIEW, part: rest.trim() == "part" },
        "watcharea" => {
            let words: Vec<&str> = rest.split_whitespace().collect();
            let n: Vec<f64> = words.iter().take(4).filter_map(|w| w.parse().ok()).collect();
            if n.len() < 4 {
                say("watcharea <x> <y> <w> <h> [confirm]");
                return None;
            }
            let confirm = words.get(4) == Some(&"confirm");
            WebRequest::WatchArea { view: VIEW, x: n[0], y: n[1], width: n[2], height: n[3], confirm }
        }
        "watches" => WebRequest::Watches,
        "checkwatches" => WebRequest::CheckWatches,
        "seenwatches" => WebRequest::SeenWatches,
        "unwatch" => match rest.trim().parse() {
            Ok(watch) => WebRequest::Unwatch { watch },
            Err(_) => {
                say("unwatch <watch>");
                return None;
            }
        },
        "setwatch" => {
            let f: Vec<&str> = rest.split_whitespace().collect();
            let every = match f.get(1) {
                Some(&"hour") => Some(Every::Hour),
                Some(&"day") => Some(Every::Day),
                Some(&"week") => Some(Every::Week),
                _ => None,
            };
            match (f.first().and_then(|w| w.parse().ok()), every, f.get(2)) {
                (Some(watch), Some(every), Some(n @ (&"on" | &"off"))) => {
                    WebRequest::SetWatch { watch, every, notify: *n == "on" }
                }
                _ => {
                    say("setwatch <watch> hour|day|week on|off");
                    return None;
                }
            }
        }
        "removebranch" => match rest.trim().split_once(' ').map(|(t, u)| (t.parse(), u)) {
            Some((Ok(trail), uri)) => WebRequest::RemoveBranch { trail, uri: uri.trim().into() },
            _ => {
                say("removebranch <trail> <uri>");
                return None;
            }
        },
        "closetrail" => match rest.trim().parse() {
            Ok(trail) => WebRequest::CloseTrail { trail },
            Err(_) => {
                say("closetrail <trail>");
                return None;
            }
        },
        "renametrail" => match rest.trim().split_once(' ').map(|(t, n)| (t.parse(), n)) {
            Some((Ok(trail), name)) => WebRequest::RenameTrail { trail, name: name.trim().into() },
            _ => {
                say("renametrail <trail> <name>");
                return None;
            }
        },
        "mute" => WebRequest::Mute { view: VIEW, muted: rest.trim() == "on" },
        "leavefullscreen" => WebRequest::LeaveFullscreen { view: VIEW },
        "shown" => WebRequest::Shown { view: VIEW, shown: rest.trim() != "off" },
        "mayunload" => WebRequest::MayUnload { view: VIEW },
        "autoplay" => match rest.trim().split_once(' ') {
            Some((site, on @ ("on" | "off"))) => WebRequest::SetSiteAutoplay { site: site.into(), allow: on == "on" },
            _ => {
                say("autoplay <site> on|off");
                return None;
            }
        },
        "save" => {
            let (n, path) = rest.split_once(' ').unwrap_or((rest, ""));
            WebRequest::SaveDownload { download: n.parse().unwrap_or(0), path: path.into() }
        }
        "" => return None,
        other => {
            say(&format!("unknown request {other}"));
            return None;
        }
    })
}

fn keep_word(k: Keep) -> &'static str {
    match k {
        Keep::Keep => "keep",
        Keep::UntilQuit => "quit",
        Keep::Forget => "forget",
    }
}

fn keep_of(w: &str) -> Option<Keep> {
    match w {
        "keep" => Some(Keep::Keep),
        "quit" => Some(Keep::UntilQuit),
        "forget" => Some(Keep::Forget),
        _ => None,
    }
}
