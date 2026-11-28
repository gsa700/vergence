# Web milestone 2: web views inside other programs' windows

*Drafted 2026-11-28 on Control, after web milestone 1 (pages in a window of
their own, vergence-web's own WPE platform, GPU frames; Dave: "lag is gone")
and the browser decisions of the same night (docs/web-milestone-1.md, "The
browser's form and the component's shape"). **Answered 2026-11-28 01:42**
(see "Dave's answers").*

**Decided already (Dave, 2026-11-27 and 11-28):**
- vergence-web is a **service process**: any program places a **web view**
  in its own window over an **engine-neutral protocol**; WebKit is never in
  the program. Its protocol takes a **window of versions** from its first
  release (packaging milestone 2, question 4).
- The **browser comes first** among its users; Mail's message view and
  Preview's HTML after.
- The browser's look: server-drawn tabs, one toolbar the browser draws, a
  hovered link's address in an overlay (View > Status Bar optional), and
  **the page scrolling up under the tabs and toolbar, frosted**: the server
  frosts a glass band, WebKit lays the page out below it (the obscured
  content insets; the inset spike passed, the patch is in our package).

## What is missing

Milestone 1's page is a window of its own: vergence-web is its own client
and its frames are its window's picture. To be *inside* a program's window,
three things are new:

1. **A region of one client's window filled by another** (the server's
   part): today a window's picture comes from its own client only.
2. **The protocol between the program and vergence-web** (open a view,
   load, back, forward, title, address, progress, ...), and vergence-web as
   a service serving many views for many programs.
3. **The toolkit's part:** a `web_view` element in vergence-ui that keeps a
   region in the window's layout and speaks that protocol, so a program
   built on the toolkit writes `web_view(&handle)` and nothing else.

## The plan

1. **Embedded regions in the native protocol** (bus version step): a
   window asks the server for a region (`Embed { window, region, rect }`,
   in points, moved and resized with the layout); the server answers with a
   one-time token. Whoever presents the token (`EmbedJoin { token }`) may
   attach pictures to that region (the same Attach, GPU or shared memory)
   and is told the region's size and scale. The server composites the
   region inside the window: clipped to it, under the window's glass band,
   frosted there with the rest. Pointer, wheel and touch over the region go
   to the region's client; the keyboard goes to it while the region has
   focus (a click in it gives it; the program's own widgets take it back).
   The program can hide, move or remove the region, and closing its window
   ends the region. **The glass band** (`Glass { window, height }`): the
   server frosts that strip over whatever the window shows, its own
   drawing and any region alike.
2. **vergence-web as a service:** one process per session, listening on an
   owner-only socket in the runtime directory (as Edit's and FileView's
   single-instance sockets), started by the first program that asks for a
   view (question 3). Each view: a WebKitWebView on our platform, its
   frames attached to the program's region through the token, its input
   from the server.
3. **The web protocol, version 1** (engine-neutral; a window of versions
   from the start): the program asks `Open { token, policy }` (policy:
   scripts, network, Protection, profile), `Load`, `LoadHtml`, `Back`,
   `Forward`, `Reload`, `Stop`, `Zoom`, `Find`, `TopInset`, `Close`; it is
   told `Title`, `Address`, `Progress`, `Security`, `Icon`, `HoveredLink`,
   `CanGoBack/Forward`, `NewViewRequested`, `ContextMenu`, `SelectList`,
   `Download`, `PermissionRequested`, `Crashed`. Encoded as the bus's own
   messages are (vergence-protocol's encoder), round-trip and fuzz tested.
4. **The toolkit's `web_view` element** (vergence-ui, vergence-widgets):
   keeps the region in step with the layout, passes the token, turns the
   protocol's events into the program's messages, draws context menus and
   select lists as the toolkit's own menus (question 5).
5. **A browser skeleton** (question 6): `vergence-browser` (Navigate), a window with
   the server's tabs (each tab a web view), the toolbar (back, forward,
   reload, the address field, the shield placeholder, the menu), the
   hovered link's overlay, the glass band over tabs and toolbar with the
   page's top inset under it. No bookmarks, history or Protection yet
   (milestone 4). **Its icon and throbber** (Dave, 2026-11-28 02:15 and
   02:17, a nod to Netscape Navigator): the icon a **sextant**, navigating
   by the stars (the 60-degree arc, the index arm, a star; simple enough
   for 16 px), on the mood of Netscape's night-blue sky over a horizon,
   never its N or ship's wheel; fallbacks an octant, or the pole star with
   a small arc; no compass (Safari's), no ship's wheel. The throbber: while
   a page loads the index arm sweeps slowly across the arc, as if taking a
   sight, and when the page has come a star glints and it settles (in the
   toolbar or on the tab; driven by `Progress`); our own drawing.
6. **Checks:** protocol round-trip and fuzz tests for the new bus messages
   and the web protocol; a display-suite scenario: a program with a web view
   region (the page's blocks inside its window at the right place, the
   program's own widgets around it), a click and typing inside the region,
   focus back to the program's field, the band frosted over the page
   scrolled under it; vergence-web restarted after a crash with the view
   showing so.

## Questions

1. **Who composites the page into the program's window:** (a) the server
   (the region above: the program never holds the page's pixels, the
   server can frost them and mark the region as web content, input goes
   straight to vergence-web); (b) the program (vergence-web hands it the
   frames; it draws them into its own picture and forwards input).
   *Lean: (a); it is what makes the frosted band and the server's own mark
   of the true site possible, and a page's pixels stay out of every
   program.*
2. **The web protocol's road:** (a) vergence-web's own socket (owner-only,
   runtime directory), the server's token tying a view to the program's
   region; (b) carried through the server's bus. *Lean: (a), as the
   single-instance apps do; the server only needs to know about regions.*
3. **vergence-web's life:** (a) started by the first program that wants a
   view, gone a short while after the last view closes; (b) started with
   the session. *Lean: (a); nobody pays for WebKit until a page is shown.*
4. **One process or one per program:** (a) one vergence-web per session,
   pages in WebKit's own web processes (one per site, as WebKit does);
   (b) one per program. *Lean: (a); WebKit already separates pages.*
5. **Context menus and select lists:** (a) drawn by the program's toolkit
   as its own menus (vergence-web sends their items, the program answers);
   (b) drawn by the server. *Lean: (a); they then look and behave as every
   other menu in the program.*
6. **The test program:** (a) the browser skeleton above (the browser comes
   first anyway); (b) a small test program with a web view beside a few
   widgets. *Lean: (a), with the display suite using a small test program
   as well.*
7. **The browser's name** in the launcher and its window: (a) "Web";
   (b) "Browser"; (c) a name of its own. *Lean: (a), as GNOME's; plain
   names are Vergence's way (FileView aside).*

## Dave's answers (2026-11-28, 01:42)

1. **(a)** The server composites the page into the program's window.
2. **(a)** vergence-web's own socket; the server's token ties a view to a
   region.
3. **(a)** On demand: started by the first program that wants a view, gone
   a while after the last closes.
4. **(a)** One vergence-web per session.
5. **(a)** Context menus and select lists drawn by the program's toolkit.
6. **(a)** The browser skeleton, and a small test program for the suite.
7. **(c) A name of its own: Navigate** (Dave, 02:12, barring conflicts;
   memory 01M8GKCQCKHEV4B14VMRYK2FZQ). The program stays
   `vergence-browser`; Navigate is its title and display name. The USPTO
   check (2026-11-28, 10:35): Reg. 4799259 is dead (cancelled March 13,
   2026); Serial 97906457 (Reg. 7465743) is a stylized logo for business
   process consulting and its online software, no browsers. Settled (Dave,
   10:37): "if they do we know how to name things".

## Progress

- Step 1a (2026-11-28, bus v49): embedded regions. `WinRequest::Embed`
  (made on first use, moved and resized after; zero size hides),
  `EmbedRemove`, `EmbedJoin` (answered `Created`, so the joining program
  treats the region as a window of its own), `WinEvent::EmbedToken`,
  `EmbedState`. Server (native.rs): a joined region is a native window
  that is never placed on the desktop, drawn inside its host
  (decor.rs, `embed_elements`, in front of the host's picture for now),
  told the region's size and the host's scale, paced by the host's frames;
  the pointer over a region goes to it (an implicit grab while a button is
  held), the host hands its keyboard to the region last clicked (and back
  when its own part is clicked), the pointer's shape is the region's; a
  host closing tells its regions' windows to close, a region's program
  ending empties the region and tells the host. Test modes: `vnative
  --region X,Y,W,H --embed-run CMD` and `vergence-web-view --embed TOKEN`.
  Seen headless on techbench: the suite's page inside a vnative window's
  region, a click and typing reaching it, the page's I-beam over its field.
  Tests 1281/1281/1266 (techbench, Hubble, kepler); display suite 42/42 on
  techbench and Hubble. Not yet: a host's rounded bottom corners over a
  region reaching them (the region is square), regions in `vctl picture`
  and thumbnails.
- Step 1b (2026-11-28, bus v50): the glass band. `WinRequest::Glass
  { window, height }`: for a window drawing under its bar, the top
  `height` points of its picture are frosted by the server over whatever
  shows there; its regions are then drawn behind its picture (which leaves
  them and the glass's ground clear), its bar is frosted over what is
  behind it (as a Wayland window's, not from its own picture), and the band
  below the bar gets a frost of its own in the bar's look (decor.rs; the
  bar's ground where there is no frost). `vnative --glass H` tries it.
  Seen headless on techbench: a page filling a window's whole picture, its
  red and blue blocks frosted under the tabs and the toolbar as one glass,
  three stand-in buttons sharp on it, the page crisp below; a click and
  typing still reach the page. Tests 1281/1281/1266; display suite 42/42 on
  techbench and Hubble.
- Step 2, with the first part of step 3 (2026-11-28): the web service and
  the web protocol, version 1. **vergence-protocol `web.rs`**: `WebRequest`
  (Hello with the oldest and newest version spoken, Open with a region's
  token and a policy, Load, LoadHtml, Back, Forward, Reload, Stop, Zoom,
  Close) and `WebEvent` (Welcome, Opened, Refused, Title, Address,
  Progress, History, HoveredLink, Crashed, Closed), on the bus's frames,
  round-trip and fuzz tested; `Connection::open` connects to
  `$XDG_RUNTIME_DIR/vergence-web.sock`, starting the service if none runs
  (`VERGENCE_WEB_SERVICE`, else beside the program, else libexec/vergence).
  **`vergence-web`** (crates/vergence-web, bin/vergence-web.rs, installed in
  libexec/vergence): one per session, a lock beside its socket deciding
  between two starts; each Open makes a web view and joins the region
  (`EmbedJoin`) on the service's own server connection; requests for a view
  go to it, WebKit's changes (its notify signals, the back-forward list's
  `changed`, `mouse-target-changed`, `web-process-terminated`) are gathered
  and told from idle time, only what changed; a program leaving closes its
  views and their regions' windows; a region going away closes its view and
  tells the program; gone 30 s (`VERGENCE_WEB_LINGER`) after its last view
  and program. The platform now keeps one host and its frames per view
  (platform.rs `Slot`), the window host and the server's events are shared
  with vergence-web-view (host.rs), and GLib's loop takes any number of
  watches and timers (`watch`, `every`, `run_loop`, `quit`). **`vweb`**
  (vergence-protocol src/bin): the program side from a shell, requests from
  its input, events printed. Display suite scenario 43: a vnative window's
  region filled through the service started on demand, the page's blocks
  at the region (cut at its edge), a click and typing reaching the page,
  LoadHtml, Load, history and Back told, Close, a second program's view
  closed when its window's program ends, the service gone after its last
  view. Display suite 43/43 on techbench and Hubble.
- Step 3 (2026-11-28): the rest of the web protocol's version 1.
  Requests: `TopInset` (our patch's `webkit_web_view_set_obscured_content_insets`,
  read as an optional call so a WebKit without it still runs; a change
  redraws the whole view, a size change undone at once, or the band would
  keep what the last frames showed there), `Edit` (cut, copy, paste, select
  all, undo, redo), `Find` (the same text again for the next match, empty
  to end), `Choose` (a select list's line), `Answer` (a permission or a
  page's dialog, by its number), `SaveDownload` (a full path, or empty to
  cancel). Told: `Security` (local, secure, mixed, insecure, broken: the
  scheme, the certificate's errors, insecure content), `LoadFailed` (not a
  load stopped for another or turned into a download), `NewViewRequested`
  (WebKit's `create` answered with no view: the program opens its own),
  `CloseRequested`, `ContextMenu` (what is under a right click, WebKit's
  own menu never shown), `SelectList` (its lines, groups, disabled and
  selected marked), `PermissionRequested` (geolocation, notifications,
  camera, microphone, screen, clipboard, other; for the page's origin),
  `ScriptDialog` (alert, confirm, prompt, leaving a page), `Found`,
  `Download`, `DownloadProgress`, `DownloadDone`. What waits for an answer
  is held in crates/vergence-web page.rs with a safe default if the
  program never gives one: a select list closed, a permission denied, a
  dialog dismissed, a download canceled when its program leaves.
  `VERGENCE_WEB_DEBUG=1` traces requests and frames. vweb reads its input
  raw (a line reader's buffer held lines poll never reported, every
  request a step late). Display suite scenario 44
  (tools/display-suite/web/asks.html): find with and without case, a
  select list chosen, a link to a new window, alert, confirm and prompt
  answered, notifications granted, a right click on a link, a download
  saved, Select All and Cut, the top inset moving the page down with
  nothing stale left in the band, a failed load, a file told as local.
  Tests 1289/1289/1274. Not yet: the site's icon (`Icon`), the policy's
  network and Protection parts and profiles (with Protection, milestone
  4), the clipboard between pages and other programs (our WPE platform has
  no clipboard yet: copy and paste stay inside WebKit). **Open for
  Navigate's glass (step 5):** at the top of a page the band above the
  document is black, since WebKit paints nothing there whatever the view's
  background color; a WebKit patch clearing it with the page's background,
  or the server filling under the region, decides it.
- Step 4 (2026-11-28): the toolkit's `web_view` element. A program keeps a
  `WebView` handle (crates/vergence-widgets web.rs) and writes
  `web_view(&handle)` in its view; the handle loads, navigates, finds,
  answers, and hands the program what the page said (`take_events`, from
  `Program::woken`; `facts()` for the title, address, progress, history,
  security, hovered link). vergence-ui: `App::embeds()` (asked after each
  frame, so scrolling moves a region without a new layout; scene points to
  window points there), `App::embed_token`, `App::embed_state`;
  `vergence_ui::Embed`. vergence-widgets: `Kind::Web`/`What::Web`
  (as wide and tall as it may be); `Ui::embeds` diffs the views laid out
  against the regions told (hidden when scrolled out, removed when gone),
  starts a view's connection the first time it is laid out; the
  connection is made on a thread of its own (the first view starts the
  service) that reads the service's events and wakes the window; requests
  wait in the handle until the view is open. A right click and a select
  list become the server's menus (`ServerMenu::Web`, `WebList`): Open Link
  in New Tab (told to the program as a page's new window is), Copy Link,
  Copy Image Address, Cut, Copy, Paste, Back, Forward, Reload, Select All;
  a select list's lines with its groups and disabled lines faint, the
  chosen line checked. The meaning tree: role "web view", the title as its
  name, the address as its value, "busy" while loading. Off the native road
  the element says pages show in a Vergence session. The test program:
  `vwebview` (vergence-widgets examples; the suite builds it). Display
  suite scenario 45: the page laid out under the toolbar across the
  window, a page's alert answered by the program, a right click's menu
  opening a new view, a select list's line chosen with the keys. Tests
  1292/1292/1277. **Correction:** step 4's commit (2a8ac47) says display
  suite 45/45 on Hubble; Hubble's run was 44/45 (scenario 44's band check,
  flaky there) and was not read before the commit. The cause and its fix
  are below (WebKit's clear-every-frame patch). Not yet: a dismissed menu does not tell the page (the
  server sends nothing when a menu closes unchosen: the select stays open
  to WebKit until the next one), regions under glass (the toolkit cannot
  yet leave a region clear in its picture: no clearing operation in the
  scene; for Navigate, step 5), a view started again after the service
  went away (a region's token works once).
- The band above the document (2026-11-28, after step 4): WebKit's
  compositor cleared a frame only while scrolling (AcceleratedSurface's
  clear, with an opaque background), so under a top inset the band above
  the document, which no layer covers, kept whatever a reused buffer last
  held (stale rows) or came out black in a new one. Our wpewebkit package's
  second patch, `clear-every-frame.patch` (2.54.3_3, installed on techbench
  and Hubble), clears each frame with the page's background; vergence-web
  turns off WebKit's damage-only compositing for each view
  (`UseDamagingInformationForCompositing`, set by name through WebKit's
  features API, read as optional calls) so the clear covers the whole frame.
  The band is now the page's background (white by default). Scenario 44
  checks it white with nothing of the page left there; 5 of 5 runs passed on
  Hubble and techbench, where it had been flaky. (A size change undone after
  the next frame was tried first and dropped: WebKit's buffers are pooled.)
- Step 5, first part (2026-11-28): **Navigate**, crates/vergence-browser
  (program `vergence-browser`): the server's tabs (`Bar::Tabs`, a + for a new
  tab, Close, Close Others, moved by dragging; tabs between windows wait),
  each tab a `WebView`, those in back laid out at no size so they keep their
  pages; the toolbar (vergence-widgets toolbar.rs, new icons Reload, Shield,
  More): Back, Forward, Reload (Stop while loading), the address field
  (`to_uri`: an address as typed, a host over HTTPS, else a DuckDuckGo
  search), **the throbber** (throbber.rs: the icon's sextant, its index arm
  sweeping across the arc while the front tab loads, the star glinting when
  it has come), the shield (its panel with Protection, milestone 4), the
  menu (the server's, with New Tab, New Window, Close Tab, Reload, About).
  A page's new window opens a tab in front; window.close() closes its tab;
  the page's dialogs get safe answers (an alert seen, a confirm or prompt
  cancelled, leaving allowed) and permissions are denied until Navigate has
  its own dialogs and the shield's panel; downloads go to ~/Downloads
  (`download_path`: no folders in the name, nothing hidden, "(2)" when
  taken). **The icon** (data/icons/vergence-browser.svg): a sextant taking a
  sight of a star over a night-blue horizon, Dave's idea, our drawing, for
  his review. The desktop entry names it Navigate (Web Browser); it does not
  claim web links (Firefox keeps them until Dave says). vergence-ui: regions
  are sent in the picture's points (a window drawing under its bar counts
  from the picture's top; the bar's inset had been taken off). Display suite
  scenario 46: the window titled from the page, the page below the toolbar
  across the window, a click reaching it, a link with a target opening a
  tab in front with its page shown.
- Step 5, second part (2026-11-28): **the glass** and **the hovered link**.
  vergence-ui `Style::glass` (points from the picture's top): sent as
  `WinRequest::Glass` when a window is created and whenever it changes (the
  first window's style is now kept, so its changes are told too); a window
  with glass keeps no ground of its own on the native road (the regions
  drawn behind its picture show where it draws nothing). Navigate's glass is
  the bar and the toolbar (`Theme::top` + 40); its pages are laid out over
  the whole window and each is told that height as its top inset, so a page
  starts below the toolbar and scrolls up under the tabs and toolbar,
  frosted (and at its top the band shows the page's background, the
  clear-every-frame patch). The hovered link's address shows in a small
  card at the window's bottom left while the pointer is on a link, drawn by
  the toolkit over the page. Scenario 46 also: scrolled a little, the red
  block shows reddened through the toolbar's glass; the hovered link's
  card. (Every literal `vergence_ui::Style` gained `glass: 0.0`.)
