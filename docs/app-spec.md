# What every Vergence app does

A list for whoever writes or ports an app, person or agent: the things an
app does so that it works like the others. Read it whole before starting; it
is kept short enough for that. ARCHITECTURE.md says how the parts fit and
CONTRIBUTING.md how to build and test; this says what an app must not leave
out.

Each rule has a number that stays (a rule taken out retires its number), the
rule, why it is one, and how it is checked:

- **toolkit**: the toolkit does it; the rule is only not to work around it.
- **check**: `tools/app-check.sh` tests it on the app in a headless session.
- **review**: a person looks; the milestone plan's checklist names it.

A rule is here because an app once left it out, or would have. A new rule
needs the same: what was missed, and how it will be checked. What cannot be
checked or looked at in a minute belongs in the whitepaper, not here.

Third draft. `tools/app-check.sh` checks APP-1, 5, 8, 10, 20, 22 and 23 by
running each app, and APP-13, 15, 27, 28, 31, 32 and 33 by reading its code
(`tools/app-check-source.py`, run first; APP-17's colors, APP-20's file
writes and APP-30's `eprintln!` and dropped results it counts, to be looked
at); an exception it allows is in `tools/app-check-allow.txt` with its
reason. APP-29 and APP-30 are checked by the faults-* scenarios (`sh
tools/display-suite/run.sh faults-`: each app with a disk that fills, a
folder read-only, a drive pulled, a mount that never answers), part of the
full run. The other rules marked **check** are a person's to look at until
the checker learns them, and those that wait on a part not built yet say so.

## The window and the session

**APP-1. The window comes back where it was.** The server does it: a
program's new window opens where its last one was closed, so an app with one
main window needs nothing of its own. An app that has several windows of one
kind open at once (Terminal's, Edit's, FileView's) keeps each one's place
by its token: `token()` gives the one kept from the last run, `token_given`
keeps what the server gives (empty, the default: the app keeps none, and its
windows go by order; "new": it keeps tokens and wants a fresh one, as a
torn-off tab's window, whose drop point then wins). A second kind of window
(Properties, Settings) has a `role()` of its own, so it never takes the main
window's place.
*Why:* window memory is the server's (Contract 2). The 2026-12-07 audit
read "keeps no token" as "opens in the middle every time"; run, every app
came back where it was put, token or not. What a token adds is several
windows of one app, each to its own place.
*How:* check (one window: moved, ended, started again: where it was put);
review for an app with several windows at once (two opened, moved apart,
closed, opened again: each in its own place).

**APP-2. A session's end is not the person closing the window.**
`session_ending()` is handled: what the app keeps of its window and its
contents (tabs, the document open, the page) stays for the next session,
and nothing is asked that the session's own dialog already asked.
*Why:* an app that treats the logout's close as the person's forgets its
window at every real logout, and only then; a test that ends the server
never sees it.
*How:* check (Log Out from the session dialog, log in: the window and what
it held are back).

**APP-3. What was open comes back.** After a logout or a crash the app
opens what it had (documents, tabs, folders, the place scrolled to where it
keeps one); closed by the person, it starts fresh.
*Why:* "remember where I was" is asked of every app sooner or later.
*How:* check, with APP-2.

**APP-4. Secondary windows close only.** Settings, Properties, About and
other windows beside the main one have a close button and no minimize or
maximize (`style()`).
*How:* check (the window's kind in `vctl windows`).

**APP-5. Idle is idle.** A window that is not seen (`seen(false)`), or in
which nothing changes, draws nothing and holds no timer; `animating()` is
true only while something moves. A caret blinks only in the window with the
keyboard (the toolkit's fields do this). A file or folder shown is watched
(`vergence_ui::watch`), not looked at on a timer; where nothing can tell (a
network share), a look every `LOOK_EVERY`. A thread that reads on a timer
(a sensor, a machine's reachable mark over the network) waits while the
window is not seen: the toolkit's `Seen` is the gate. An app whose window
shows live readings (System Monitor, Disks) reads while seen, and is at
rest minimized.
*Why:* CONTRIBUTING.md, "Mind the battery".
*How:* check (the app left alone for ten seconds: no frames, at most two
wakeups; an app of live readings minimized).

## Menus, keys and the pointer

**APP-6. The app menu holds the app's commands.** `commands()` gives them,
each with its shortcut where it has one; the app has no menu bar and no
menu button of its own. About and Quit are the server's and need nothing.
*Why:* one place for commands in every app; a shortcut that is not in the
menu is not found.
*How:* check (the app menu is not empty; every shortcut the app answers to
is named in it: review).

**APP-7. Right-click menus are the server's.** A menu is opened with
`Window::menu` (or an element's `on_menu`), never drawn by the app.
*Why:* one kind of menu, placed, scrolled and themed in one way.
*How:* review (no popup of the app's own acting as a menu).

**APP-8. The standard keys do the standard things.** They are the roles'
keys, one table for every app (vergence-protocol's commands): an app
gives a command its role (Close tab, Find, Zoom in) and has the key. Ctrl+Q
quits and Alt+F4 closes the window: the server's. Ctrl+W closes the tab,
or the window where there are no tabs; Ctrl+, opens the app's settings;
Ctrl+F finds; Ctrl+R and F5 read again; Ctrl+0 is the actual size; F11 is
the whole screen; Alt+Left and Alt+Right go back and forward (APP-9);
Ctrl+Z and Ctrl+Shift+Z undo and redo where there is something to undo;
Escape lets go of what is under way; F1 lists the app's keys (the
toolkit's window, made from the app's table).
*How:* toolkit (a key that is a command's arrives as the command); check
(`vctl commands`: every key in the app's table is one a key can be, and
no two commands answer to the same; Ctrl+, opens a window named
"<App> Settings").

**APP-32. A command's keys are in its table, never checked in the app's
code.** An app lists its commands with their keys (`commands`); the
toolkit sends a key no control used, that the table lists, as the command
(`command`), the way its menu line does. The app tests no Ctrl or Alt key
itself. Plain keys that are the app's own (a player's Space, a viewer's R)
may be read in its code, and are listed in the table all the same.
*Why:* a key in the menu was only a label, and each app answered it in
code of its own or forgot to: Ctrl+Q worked nowhere, Ctrl+W in half the
apps, System Monitor's keys not at all; a command that was off still ran
from its key; Shift was ignored in one app and not the next. One table
and one matcher make the menu, the key and the Keyboard Shortcuts window
say the same thing.
*How:* toolkit; check (the source scan: no line of an app that tests Ctrl
or Alt with a letter's key; a chord that is no command is allowed with
its reason).

**APP-9. Back and Forward wherever there is history.** An app with places
gone through (folders, pages) answers the mouse's side buttons and
Alt+Left and Alt+Right as its Back and Forward buttons.
*How:* check.

**APP-31. The keypad's Enter is Enter.** Wherever Enter does something (a
field's submit, a button, a menu line, a dialog's answer, an app's own
shortcut), the keypad's Enter does the same.
*Why:* it is a key of its own (KP_Enter, not Return), and code that answered
Return alone left it out: a path pasted into FileView's address field
went nowhere when the keypad's Enter was pressed.
*How:* toolkit (its fields, buttons, menus and dialogs take KP_Enter as
Return); check (the source scan: no file of an app that compares a key with
Return and never with KP_Enter).

## What can be read of it

**APP-10. Every control has a name.** Each button, field, switch, choice,
slider and list row has a `name()` that says what it is for without the
picture or its neighbors ("Rename Errand 1", not "Rename"); a control that
shows a value gives it (`value()`).
*Why:* the meaning tree is what a screen reader, the agent interface and
the display suite all read. An unnamed button is invisible to all three.
*How:* check (`vctl tree`: no control with an empty name, none with the
same name twice in a window unless they do the same thing).

**APP-11. A part that changes kind keeps a name the tests can find.** When
a label becomes a button, or a row a link, its name is chosen on purpose
and the scenarios that looked for the old one are run.
*Why:* the tree is an interface; changing it without looking breaks
whatever read it.
*How:* the display suite (run the app's scenarios before pushing).

**APP-12. Text is the toolkit's.** Labels, fields and text areas come from
the toolkit, so they follow the text size, the font and the scale; no text
is drawn into a picture.
*How:* review; check (the text factor changed: nothing clipped).

## The toolkit's parts

**APP-13. Scrolling is the toolkit's `scroll`.** Never a scroll bar of the
app's own; content keeps clear of the bar.
*Why:* thin bars, the wheel's speed, smooth scrolling and touch are set in
one place.
*How:* check (the source scan: no scroll bar code in the app); review.

**APP-14. Open and Save are the toolkit's file dialog; choices are its
dialogs.** Likewise the color picker and the About window.
*How:* review.

**APP-33. An app's About shows its icon, and is the toolkit's.**
`about::About` finds the icon by the app's id, as the dock does, and shows it
beside the name; an app gives only its id, name, version and a sentence.
*Why:* About said what an app was in words and never showed the picture it is
known by.
*How:* check (the source scan: a window of the app's own titled "About ...";
scenario 260 opens every About and looks for the icon).

**APP-34. A few fixed views are words in the bar, never tabs.** An app with
two to five views it always has says them with `BarRow::named(..).views(..)`,
beside its name; one that goes through steps shows them with `steps(..)`, and
says the step in the window too, since a step in the bar is only seen. Tabs
are for what the person opens and closes.
*Why:* a tab promises that it can be closed, moved and torn off; a view drawn
as one looks like a document. A step that looks like a button is pressed.
*How:* review.

**APP-15. Settings are a window of the toolkit's settings kind,** with
pages down its side where there is more than one, opened by Ctrl+, and from
the app menu; a setting takes effect at once, with no OK or Apply.
*How:* check (APP-8; the source scan: no window of the app's own titled
"... Settings"), review.

**APP-16. Untrusted files are read in a confined helper.** Pictures,
archives, documents and media from outside are decoded by vergence-decode
(or a helper confined the same way), never in the app's own process.
*Why:* CONTRIBUTING.md, Security.
*How:* review.

## The look

**APP-17. Light and dark, the accent, every scale.** Colors come from the
`Theme` given to `view`; none is written into the app, except a picture's
own. The app is looked at in both looks, with another accent, and at
scales 1, 1.25, 1.5 and 2.
*How:* check (shots in both looks and four scales: nothing unreadable,
nothing clipped: review of the shots).

**APP-28. A part two apps would draw is the toolkit's.** If the toolkit
doesn't have it, it is added there first, then used. An app never styles a
shared part on its own: a sidebar, a list's rows, a divider, a heading, a
search field, a tab. A change to a shared part reaches every app, so it is
shown before and after first.
*Why:* parts each app styled for itself drifted apart and took a day of
uniformity work to bring back together (Marginal, Disks, AlbumWall,
Navigate's settings).
*How:* check (the source scan: a button look of the app's own, pointer
handling or a cursor outside the toolkit, a search field without the
search style); review. A drawing a part of which is chosen (a crop) says
what each point is over with `part_chooser`, and the toolkit gives the
pointer's shape.

**APP-18. The icon holds on a dark dock and a light one.** A tile with an
edge of its own, drawn on the 64 grid, readable at 16 pixels; a dark tile
has a lit rim.
*Why:* a near-black tile has no outline on a dark dock and disappears.
*How:* check (the icon on both docks: its edge differs from the dock
around it).

**APP-19. Changes of look that reach every app are shown first.** A before
and an after, and the maintainer's yes (CLAUDE.md, Working with the
maintainer).
*How:* review.

## When the work is long or goes wrong

**APP-29. Long work is off the window's thread.** Reading a folder or a
file, saving, copying, asking a drive or a mount (`df`, a pool, free
space), a helper's answer: anything that can take long or never come back
runs on a thread of its own, its answer sent to the window as mail with a
waker, the way every app already does some of it. The window shows at once
and keeps answering meanwhile, saying what it waits for when the wait
shows.
*Why:* principle 9 (the answer before the work). A folder on a network
mount that never answered left FileView and Disks with no window at all,
and System Monitor not responding, on the first fault run (2026-12-14); the
audit of that day found long work on the window's thread in nine apps.
*How:* check (the faults-* scenarios: a mount that never answers, a slow
disk, through vergence-faults; `vctl running` says whether the app still
answers the server).

**APP-30. A failure is said where the person is.** An action the person
asked for that fails (a save, a copy, a move, opening a file, a drive or a
connection that went) says so in the window, in words that say what
failed and what was left as it was, or asks in a dialog when the person
must choose what now; never only on standard error or in a log. Nothing
already there is lost to the failure: the file on disk as it was, the
unsaved work still there to save elsewhere.
*Why:* Close-Up's failed saves (a read-only folder, a full disk) went only
to stderr on the first fault run: the person saw nothing and closed the
window believing the picture saved. Edit showed it right ("notes.txt could
not be saved: …", the typing kept, the file as it was).
*How:* check (the faults-* scenarios: a full disk, a read-only folder, a
drive pulled, through tools/fault-place.sh); the source scan counts each
`eprintln!` in an app and each fallible save's result dropped, to be looked
at once and allowed with its reason or fixed.

## Files, privacy and the network

**APP-20. What the app keeps is the person's alone.** State and settings
are written owner-only (the toolkit's `session::write_private`), in the
state and config folders, never in the home folder's top level.
*How:* check (files made by the app: mode 0600, under
`~/.local/state/vergence`, `~/.config/vergence` or the app's data folder).

**APP-21. No network unless that is what the app is for,** and then only
what the person asked for: opening the app fetches nothing.
*How:* check (the app opened and left alone: no connection made).

## Other machines and secrets

**APP-24. The app keeps no secret of its own.** A password, key or token
the person saves goes to the password store; the app is given the one entry
it needs, never the store, and writes no secret into its own files.
*Why:* a secret in an app's file is read by whatever reads the file, copied
with every backup and left behind when the app goes; one store is one place
to lock, look through and empty. Remote and FileView both sign in to
other machines, and each would have kept its own.
*How:* review until the password store exists; then check (a test entry's
secret looked for in every file the app kept: not found).

**APP-25. Another machine is reached through Connect.** An app that
connects to another machine uses the shared Connect piece: its list of
saved machines, its sign-in card in the connection's own window, its words
for each failure.
*Why:* two apps that sign in each their own way ask twice, fail in
different words and keep two lists.
*How:* review (no SSH or sign-in code of the app's own); check once Connect
exists (a refused sign-in shows Connect's words).

**APP-26. A connection leaves nothing behind unless it is saved.** A
connection the person did not save leaves no entry in the list, keeps the
other machine's host key only while it lasts, leaves no socket once its
window closes and nothing of the other machine on the clipboard; setting up
a key is offered, never done unasked.
*Why:* the machine a person connects from may not be their own. This is
Connect's rule, not every app's: history and recent files are kept as
before.
*How:* check once Connect exists (an unsaved connection to a test machine,
closed: no new file in the home, no socket left).

## Packaging and tests

**APP-22. A package of its own, a version that says how done it is.** A
desktop entry and an icon named after the program; the crate's version on
the scale in docs/packaging.md; `bus_needs()` the oldest bus it works with.
*How:* check (the entry and icon exist and name each other; the package
template is the generated one).

**APP-23. At least one scenario in the display suite.** It opens the app,
does the main thing the app is for, and checks the result by the tree and
by pixels. A fix for something missed adds the check that would have found
it.
*How:* check (a scenario names the app).

**APP-27. No version written into the code.** Vergence's version is the
installed core's, read when it is shown (`about::vergence_version()`, from
the core's `share/vergence/version`); a core app shows no other ("About
Vergence" opens Settings › About). An app with a version of its own takes
it from its crate (`CARGO_PKG_VERSION`) in its About and `--version` alone,
and says which Vergence it runs on by the same call. Never a version in a
string, and never Vergence's as it was when the app was built.
*Why:* every About said "For Vergence" the version it was built with; app
packages built at 0.5.0 said 0.5.0 on a 0.6 core (Navigate 0.6.4 among
them).
*How:* check (the source scan: a version in a string in an app's code, or
`CARGO_PKG_VERSION` outside its About and `--version`).

## Not rules yet

Things seen once and not yet written as rules, until it is clear what the
rule is and how to check it, each with what it waits for:

- **Padding and sizes between apps**: the layout system (a unit, a scale of
  sizes and the relations between them) and a check over `vctl tree` that
  measures them. The next of these to be written.
- **The pointer's shape over each kind of control**: the server giving a
  shape by the kind of element under the pointer; then a check over the
  tree.
- **Drag and drop between apps**: the toolkit's drag and drop between
  windows (Remote's files step needs the same).
- **Printing**: a way to print at all.
