# Code we did not write: to review, and perhaps rewrite

This is the list of code we did not write, kept so that it can be reviewed
later and perhaps rewritten. The rule for adding to it is the borrowing
rule (CONTRIBUTING.md: nothing borrowed unless it is necessary and agreed
first); the policy record is whitepaper §8's table. Licenses are in
THIRD-PARTY-NOTICES.md (tools/notices.py).

Each entry: what it is, where, what we use it for, and what a review should
decide. Nothing here is scheduled; it is the list to work from when there is
time, or when one of them gets in the way.

## 1. Copied into our tree

### Smithay's smallvil example (MIT)

Where: `crates/vergence-server`, the files whose first line says "Based on
Smithay's smallvil example": `main.rs` (144 lines today), `state.rs` (417),
`winit.rs` (189), `handlers/mod.rs` (177), `handlers/compositor.rs` (64),
`handlers/xdg_shell.rs` (251). License: `LICENSE-smithay.txt`.

**Seat milestone 1 took out the input part:** `grabs/` (598
lines, the move and resize grabs) is deleted, replaced by our own in
`dispatch.rs`; `input.rs` (427 lines then, 267 now) is rewritten in our own
words and no longer carries the attribution; `xdg_shell.rs` lost its grab
code (311 to 251). The decisions themselves are crates/vergence-seat (no
Smithay in it). So 1,025 lines of smallvil's input code are gone or
rewritten; 1,242 lines of files still marked as smallvil's remain.

The server started from it and these files have been rewritten
heavily since (energy, touch, the shelf, `Win`, keyboard repeat, placement),
so the counts are today's file sizes, not smallvil's share. Review: go
through each file, mark what is still smallvil's, and rewrite those parts in
our own words, so the attribution can go and the files read as one design.
Natural moment: native milestone 1 steps 3 to 5, which touch `state.rs`,
`input.rs`, the grabs and `xdg_shell.rs` anyway.

### Hymie's decoders: minimp3 (CC0) and Apple's ALAC (Apache-2.0), by way of C#

Where: `crates/vergence-hymie/src/mp3.rs` and `mp3_tables.rs` (minimp3,
lieff, at ea99364, dedicated to the public domain), `src/alac.rs` (Apple's
ALAC decoder at c38887c, Copyright (c) 2011 Apple Inc., Apache-2.0; its
license in `crates/vergence-hymie/licenses/alac-LICENSE.txt`). Both came
through Hymie, AlbumWall's engine (Spindle, C#), which ported them line
for line; preview milestone 1 carried them to safe Rust, names kept for
cross-reference. FLAC, WAV, the MP4 reader, the tags and ReplayGain are our
own (Deadwax's and Hymie's). Review: none needed for license (CC0,
Apache-2.0); a later rewrite only if the decoders become hard to keep.

**AAC: FAAD2 (GPL-2.0-or-later), apart.** `crates/vergence-hymie-aac`
(its crate licensed GPL-2.0-or-later, `licenses/faad2-COPYING.txt`): FAAD2's
AAC-LC path at 521d105 (code copyright Nero AG), by way of Hymie's Aac.cs,
used only by its own confined helper program, libexec/vergence/
vergence-hymie-aac. No
other crate links it: vergence-hymie's MP4 reader takes a frame decoder
through a license-neutral hook, and the sound client hands an AAC file to
that helper when the main one answers that it needs it. Packages must ship
that program under the GPL with its source. Review: an AAC decoder of our
own would let it join the rest; nothing forces it.

### SCOWL word lists (permissive, MIT-like), as data

Where: `data/words/en_US.txt` (123,679 words, about 1.2 MB), made by
`tools/make-words.py` from SCOWL 2020.12.07 (Kevin Atkinson's Spell
Checker Oriented Word Lists; sizes 10 to 60, American spelling, as
Hunspell's en_US); its terms in `data/words/SCOWL-COPYRIGHT.txt`, installed
beside it and printed in THIRD-PARTY-NOTICES.md. Vergence ships its own
copy rather than relying on the system's (editor milestone 1, question 3).
The checker reading it is ours (crates/vergence-spell); only the words are
borrowed.

Review: none needed for the code. Writing our own list of English words is
not a sensible project; other languages would come the same way, from
lists under terms like these.

### The WHATWG Encoding Standard's index files (CC BY 4.0), as data

Where: `data/encodings/index-windows-1252.txt` and `index-iso-8859-15.txt`,
unchanged, made into `crates/vergence-edit/src/encoding/tables.rs` (each
encoding's characters for bytes 0x80 to 0xFF, 128 a table) by
`tools/make-text-encodings.py`; the notice in
`data/encodings/WHATWG-LICENSE.txt`, printed in THIRD-PARTY-NOTICES.md.
The decoding and encoding, the detection and Edit's questions are ours
(crates/vergence-edit/src/encoding/mod.rs).

For mail, which arrives in whatever set its writer's program used: the
index file of every single-byte encoding the standard has (27 of them),
and `encodings.json` for the names each goes by, unchanged, made into
`crates/vergence-mime/src/charset/tables.rs` by the same tool
(`tools/make-text-encodings.py mail`). The reading is ours
(crates/vergence-mime/src/charset.rs), and runs only in the confined
helper. The encodings of more than one byte are not taken.

Review: none needed for the code. The tables are the standard's
definitions; a newer index is the generator run again.

### The CommonMark and GitHub Flavored Markdown specs' examples (CC BY-SA 4.0), as test data

Where: `data/commonmark/spec-0.31.2.json` (CommonMark 0.31.2's 652
examples) and `gfm-spec-0.29.txt` (the GitHub spec, of which only the 24
extension examples are read), unchanged; the notice in
`data/commonmark/LICENSE.txt`. Read only by crates/vergence-markdown's
tests (tests.rs), to check the reader against the specs; never built into
a program, so they are not in THIRD-PARTY-NOTICES.md. The reader, its HTML
writer for the tests and the JSON reading are ours.

Review: none needed. A newer spec is the file replaced and the tests run
again.

### The Unicode Character Database (Unicode License v3), as data

Where: `crates/vergence-text/src/unicode/tables.rs` (each code point's
width in a terminal's cells, grapheme cluster break property,
Extended_Pictographic, Indic_Conjunct_Break, emoji presentation and
variation, as 2,464 runs), `break_tests.rs` (Unicode's grapheme break
test cases), and `crates/vergence-deadwax/src/nfkd.rs` (compatibility
decompositions for a title match), made by `tools/make-unicode-tables.py`
from the UCD 18.0.0's files; the license in
`data/unicode/Unicode-LICENSE.txt`, printed in THIRD-PARTY-NOTICES.md. The
code reading the property tables, the UAX #29 rules and the cluster widths
are ours (crates/vergence-text/src/unicode.rs).

Review: none needed for the code. The properties are Unicode's definitions;
a newer Unicode is the generator run again.

### Inter and JetBrains Mono (SIL Open Font License 1.1), as data

Where: `data/fonts/` (about 2.4 MB): Inter 4.1's variable fonts
(InterVariable.ttf, InterVariable-Italic.ttf) and JetBrains Mono 2.304's
(JetBrainsMono-Variable.ttf and -Italic, renamed from `[wght]`), each with
its license; installed in `share/vergence/fonts`. SHA-256 as downloaded
from the projects' GitHub releases: InterVariable.ttf
4989b125…0ccaf, InterVariable-Italic.ttf d6f1f6a1…44586f,
JetBrainsMono[wght].ttf 662a196d…cac016, JetBrainsMono-Italic[wght].ttf
f115aaa1…1063f2. The fonts ship with Vergence so that every system looks
the same; Inter and JetBrains Mono were chosen, the OFL accepted. The
code that reads and draws them is ours (crates/vergence-text); a family
the system has itself is used from the system, ours the fallback.

**Liberation 2.1.5** (SIL OFL 1.1, with the Reserved Font Name
"Liberation"): Liberation Sans,
Serif and Mono, regular, bold, italic and bold italic (twelve TTFs, about
4.2 MB) with Liberation-OFL.txt, from liberationfonts/liberation-fonts's
release asset liberation-fonts-ttf-2.1.5.tar.gz (SHA-256 7191c669…8f25d0),
unchanged. Why: the PDF reader draws a font a PDF does not embed with a
stand-in, and these are metric-compatible with Helvetica, Times and
Courier, so lines keep their length and shape on every machine. Read and drawn by our own
code (crates/vergence-pdf font/truetype.rs).

Review: the roadmap's plan for fonts of our own ("not every font, just a
few") would replace these; until then they are the default.
The OFL lets them be shipped with the software and modified under another
name; it forbids selling them alone.

### A public-domain photograph, in the optional wallpapers' previews

Where: `data/wallpaper-previews/1/desert-flash.jpg` (384 x 216), the
preview of a picture in the optional wallpaper collection 1 (its own
package, built from github.com/gsa700/vergence-wallpapers, which records
every picture's origin in `1/CREDITS`). That picture is re-rendered at 16:9
and 8K from a photograph of Operation Buster-Jangle's "Easy" shot, Nevada
Test Site, 1951: US government work (Defense Threat Reduction Agency
records, RG 374), public domain ("Unrestricted" at the National Archives,
catalog.archives.gov/id/146765030). The collection's other pictures, and
their previews here, were made for Vergence with image generation tools
and are under Vergence's own terms.

Review: none needed; a public-domain work carries no terms. Collections are
frozen once shipped, so this entry changes only with a new collection.

### drm-rs 0.14.1 (MIT), patched

Where: `third_party/drm-rs` (about 4,700 lines of Rust), our patch in
`patches/drm-rs-freebsd-node.patch` (see `patches/README.md`). Smithay's DRM
crate; we carry it for the FreeBSD node fix, and the fix is meant to go
upstream.

Review: once upstream has the fix, drop our copy and depend on the release.
Rewriting drm-rs belongs with the decision about Smithay's DRM back end
below, not on its own.

## 2. Depended on (whitepaper §8)

### Smithay (MIT), git rev 65aa86f

The server's Wayland front end, DRM/KMS and input back ends, the renderer.
By far the largest borrowed part, and moving to a support role. Step 2 of
native milestone 1 (`Win`) already put our own
window element in front of Smithay's. Review per piece: the native protocol
replaces its Wayland-facing parts for our own tools; the renderer is a
candidate for vergence-render; the DRM and input back ends are the last and
hardest (they wrap the OS interfaces, which are not borrowing).

**What the native milestone showed (steps 2 to 4).** Smithay
assumes every window is a Wayland or X11 window, and each native feature
went around it rather than through it: its `Window` knows only those two
(hence `Win`); pointer and touch focus are typed as `WlSurface` (native
windows run on a parallel pointer and touch path); the keyboard focus
callback holds the keyboard's lock (the server froze when our code read
the keymap there); useful pieces are private (the cursor-shape table was
rewritten). Past a certain amount of working around other people's code,
writing our own is easier, as Deadwax and AlbumWall showed. The seams are
where our own code already stands beside it:
`Win`, the native pointer focus, `ClipOwner`.

**Order of replacement, after native milestone 1:**

1. **The seat**: our own input dispatch, focus and grabs, with Wayland
   surfaces one kind of target among others. Removes the parallel pointer
   and touch paths and the keyboard lock hazard.
2. **The window space and the renderer**: the server draws with
   vergence-render, as the toolkit does; `Win` becomes the server's own
   element without Smithay's `Window` behind every case.
3. **The Wayland front end**: kept as long as other people's applications
   speak Wayland. It is the part Smithay does best and was always meant to
   be an edge.
4. **The DRM/KMS and input back ends**, last: thin wrappers over the OS's
   interfaces, which are not borrowing (the drm-rs patch goes with them).

Step 1 is done (seat milestone 1):
every pointer, keyboard and touch event goes through our seat; Smithay's
pointer, keyboard and touch are called only for Wayland and X11 surfaces;
the parallel native paths and the keyboard lock hazard are gone. Kept on
purpose: Smithay's drag and drop between Wayland
programs (the seat's Edge grab), and its keyboard as the Wayland edge, fed
every key beside our own xkb state.

**The xdg-dialog protocol (window styles milestone 1).**
Smithay's `wayland::shell::xdg::dialog` (in the `wayland_frontend` feature,
no new dependency) answers GTK's and Qt's modal hint at the Wayland edge;
the server records the hint on the window and decides what modal does.
Goes with the rest of the Wayland front end when that is replaced.

### libinput, libseat/seatd, xkbcommon (through Smithay)

Input devices, seat and device access, keymaps. C libraries every Wayland
desktop uses. Review: keep unless one of them blocks us (FreeBSD support
included); xkbcommon's keymap handling is the most likely to stay for good.
Since seat milestone 1 the server also uses xkbcommon directly (the same
crate and version Smithay builds on) for its own keyboard state, keys.rs.

### libarchive (BSD 2-clause), linked from the system

Archive milestone 1 (the borrowing agreed):
reading archives (zip, tar and its compressed kinds, 7z, rar and more) in
the confined helper `vergence-unpack`, and writing Compress's .zip, through
our own small FFI (crates/vergence-archive/src/ffi.rs; no bindings crate).
Linked from the system, not shipped: Void's package manager is built on
it, FreeBSD has it in its base system. It replaced the plan of running the
bsdtar program, which writes files by its own checks and cannot be
confined on FreeBSD (Capsicum ends at exec). Only the helper calls its
read side, after confinement; our code makes every file. Review: keep; our
own readers for deflate, xz, zstd, bzip2, LZMA and rar are months of work,
and the formats' corner cases are where the security bugs live. Watch: its
writers pass names through the locale's character set (make.rs sets a
per-thread UTF-8 locale), and its pax writer crashed on a non-ASCII UTF-8
name in the C locale (3.8.11; the app writes only .zip).

### OpenSSL (Apache-2.0), linked from the system

AlbumWall milestone 2 (question 2: the system's OpenSSL in a confined
helper): HTTPS for our own HTTP
client (crates/vergence-http), so a music server can be reached from
outside the local network. Only the helper `vergence-tls` links it, through our own
small FFI (crates/vergence-tls/src/bin/vergence-tls.rs; no bindings
crate). Linked from the system, not shipped: Void's package manager uses
it, FreeBSD has it in its base system. The program connects the socket and
hands it to the helper, which loads the system's certificates, confines
itself (no file system, no network of its own; poll and getpid added to
the Linux filter), and only then reads a byte from the server: a flaw in
OpenSSL reaches no further than the helper. It checks the certificate
chain and the name (or address) asked for, TLS 1.2 at least. Review: keep;
our own TLS would be months of work, and cryptography is where writing our
own is the risk rather than the safety. The alternatives weighed: rustls
and a crypto library as crates (several crates and a crypto implementation
brought in), or HTTP only. Watch: glibc opened /etc/localtime when a
certificate's dates were checked (the helper sets TZ=UTC0 first).

### libsodium (ISC), linked from the system

The cryptography under the store of saved passwords
(crates/vergence-keys): Argon2id, which makes a password slow to guess,
XChaCha20-Poly1305, which seals, BLAKE2b, which makes one key from
another, random bytes from the kernel, and memory for keys that stays out
of swap. Only crates/vergence-keys calls it, through our own small FFI
(src/crypto.rs; no bindings crate); nothing it is given comes from the
network. Linked from the system, not shipped: Void, Debian and FreeBSD
package it. Review: keep; as with TLS, writing our own is the risk rather
than the safety. The alternatives weighed: the RustCrypto crates (several
crates, and no outside audit of its Argon2 found) and the system's
OpenSSL (Argon2id only since 3.2, no XChaCha20, no locked memory of its
own). Rules, each from reading its source and testing it: it answers known
questions right before it is trusted with a key; the stack is wiped after
each call that had a key, since it leaves pieces there; whether memory was
really locked is checked, since its allocator does not say; a file is read
back and opened before it replaces another. The tests compare it with
OpenSSL, which shares no code with it. Watch: the working memory of
Argon2id is freed without being wiped or locked.

### SQLite (public domain), linked from the system

The database a mail store keeps what exists nowhere else
in (which message is in which folder, flags, drafts, changes not yet sent
to the server), through our own small FFI (crates/vergence-sqlite/src/
ffi.rs; no bindings crate). Linked from the system, not shipped: WPE
WebKit already brings it to every machine Vergence runs Navigate on. Our
own would be a durable log, recovery after a crash, indexes and a query
layer, and its bugs would lose mail. Only vergence-sqlite calls it: files
opened private and without following links, changes logged ahead and
flushed at each commit, the schema's own tables closed to SQL, and SQL
always the program's own text with values bound to it. Review: keep.
Watch: its full-text search (FTS5) is a build option of the system's
library (`has_full_text_search`); a search index has to be able to do
without it or say so.

### Xwayland

X11 applications, off by default. Review: keep as the only
X11 route, or drop X11 entirely; an X server of our own is not planned.

### WPE WebKit (LGPL-2.1 and BSD), loaded from the system at run time

Navigate's pages, and any program's page (ARCHITECTURE.md, the web
service). Only the web service `vergence-web` loads it, through our own
small FFI (crates/vergence-web/src/ffi.rs; no bindings crate), behind a
WPE platform of our own; no program links it. Not shipped: the system's
package (wpewebkit on Void, built with WebKit's sandbox). WebKit runs
each site's pages in web processes of their own, each in that sandbox:
bubblewrap gives it a view of the system with almost none of the
person's files (their home folder is empty there), seccomp filters its
system calls, and xdg-dbus-proxy lets it reach only the bus names WebKit
allows. The service keeps what it is given (cookies, site data) under
the person's own data folder. Review: keep; a web engine of our own is
not planned. Watch: its releases for security fixes (the security
watcher).

### bubblewrap (LGPL-2.1-or-later) and xdg-dbus-proxy (GPL-3.0-or-later), run by WebKit

The sandbox around Navigate's web processes (above): WebKit starts each
web process through bubblewrap (`bwrap`, unprivileged, with user
namespaces) and its bus connections through xdg-dbus-proxy, the same two
programs Flatpak uses. Not shipped: the system's packages, which the
core depends on, so no page runs outside the sandbox. Review: keep;
a sandbox of our own is not planned while WebKit brings its own.

It brings **PDF.js** (Mozilla's PDF viewer, Apache-2.0, the one Firefox
uses) inside the library: a PDF opened in Navigate is shown by it, as a
page in WebKit's sandbox (WebKit's `PDFJSViewerEnabled` setting, on by
default; Navigate leaves it as it is). Our own PDF reader (vergence-pdf:
Reader, FileView's preview) does not use it. Review: keep;
a later "Open in Reader" could hand a PDF to our own reader.

### libpipewire (MIT), loaded from the system at run time

Screen sharing for other programs: the desktop portal's ScreenCast hands
a program a PipeWire video node, which is what browsers in calls and OBS
read. Only the helper `vergence-screencast` (libexec) loads it, by dlopen
through our own small FFI (crates/vergence-screencast/src/bin/
vergence-screencast/pw.rs: fourteen functions; the stream's format,
written in SPA pods, is built by our own code in src/pod.rs, since the
library builds them with C macros). Nothing links it; the server never
loads it. Not shipped: PipeWire's own package, already on any machine
where a program wants to share the screen (the program reads the stream
through it). The helper is confined as the playing helper is. Review:
keep; our own PipeWire client (its socket protocol, pods and buffer
passing) was weighed and set aside as the most work for a protocol that
changes.

### GStreamer (LGPL-2.1-or-later), loaded from the system at run time

Video and sound the project's own code does not decode, and the encoders
for screen recordings. Two helpers in libexec load it, by dlopen through
our own small binding (crates/vergence-play/src/bin/vergence-play/gst.rs:
only the calls used, each read with dlsym; of its structures only those
whose layouts are part of its ABI), shared by both:

- **vergence-play**: the Media Player's video and the sound formats Hymie
  lacks, and Space's preview of them. The app opens the file and hands the
  helper its descriptor; the helper draws the pictures into the window's
  region on a connection of its own, so the app never holds a picture and
  nothing of GStreamer is loaded into it. The formats Hymie decodes (WAV,
  FLAC, MP3, ALAC, AAC in MPEG-4) are played by Hymie instead.
- **vergence-record**: screen recordings. The server hands it the screen's
  pictures (in graphics memory where the encoder takes them) and the file
  it opened; GStreamer encodes them, with the graphics chip's encoder
  through VA-API where one takes the size, openh264 in software otherwise,
  and the session's sound (AAC in MP4, Opus in WebM).

Both are confined before GStreamer starts (confine.rs, shared): no
person's files, no network, no programs started. WPE WebKit (above) also
plays a page's video and sound through the system's GStreamer, in its own
sandboxed processes. Nothing links it; the server and the apps never load
it. Not shipped: the system's packages (gstreamer1 and gst-plugins-base1,
-good1 and -bad1 on Void, which the core depends on; without -bad nothing
can be recorded), so the codecs a system carries are its own choice.
Review: keep; our own demuxers and video decoders and encoders are years
of work, and video codecs are where both the patents and the security
bugs are. Watch: its plugins' security fixes (the security watcher); a
library of it that loads Wayland at run time (whitepaper §10, item 17).

### ab_glyph, owned_ttf_parser, ab_glyph_rasterizer (Apache-2.0)

Glyph outlines and rasterizing, in the server's title bars and in
vergence-text; in vergence-text also an emoji font's color pictures (the
PNG `CBDT`/`sbix` holds for a glyph, through owned_ttf_parser), decoded by
png and scaled by our own code. Small. Review: our own font reading and rasterizer is a
contained project; text shaping is a separate, larger question (whitepaper
§10, item 8).

### resvg (Apache-2.0 OR MIT)

SVG wallpapers and icons. Review: keep for SVG (a full SVG renderer is
large), or limit what we accept and draw it with vergence-render.

### image, png, xcursor (MIT / Apache-2.0)

Decoding wallpapers and pictures, reading cursor themes. Files milestone 1
turns on `image`'s GIF and WebP decoders (the `gif` and
`image-webp` crates, pure Rust, MIT / Apache-2.0) for Close-Up, run in the
decode helper; BMP is decoded by our own code. Since PDF milestone 1
step 9, vergence-decode also calls `zune-jpeg` and
`zune-core` (MIT / Apache-2.0 / Zlib), the JPEG decoder `image` already
used, directly: the PDF reader needs a JPEG's CMYK samples as stored, and
`image` only hands out RGB (it turned plain CMYK photos in PDFs black or
negative). No new code came in, only the direct use. Review: the image
decoders read untrusted files, so they belong to the isolation work in
whitepaper §6.10 whichever way this goes; png and xcursor are small enough
to replace. vergence-text uses png too, for emoji fonts' pictures (a font
file is untrusted: the decode is bounded in size and memory there).
Since Marginal's art picker, the decode helper also uses `image`'s JPEG
encoder (in the crate all along, behind the same `jpeg` feature) to make a
cover.jpg or back.jpg: cropped or padded to a square, shrunk, encoded again
(vergence-decode's art module). No new code came in, only the use, and it
runs in the confined helper with the decoding.

### toml, serde, bitflags, tracing, tracing-subscriber

The settings file format, its (de)serialization, flag types, logging.
Everyday Rust crates. Review: low priority; replacing them buys little.

### Adwaita cursor theme (artwork, read at run time)

The pointer. Not shipped by us. Review: draw our own cursors.

### udisks2 (Linux; a system daemon, talked to over D-Bus)

Mounts a drive plugged in, unmounts and powers it off on Eject (files
milestone 1). Not linked or shipped: vergence-media talks to it with our own
D-Bus client (vergence-dbus client.rs), and polkit decides what the
session may do. FreeBSD uses the base system's automounter instead
(autofs, /etc/autofs/special_vergence_media wrapping special_media, and our
setuid helper media-eject). Review: our own root helper that finds and
mounts drives on Linux too, if udisks ever stands in the way.

### BlueZ's bluetoothd (GPL-2.0-or-later; a system daemon, talked to over D-Bus)

Pairs, connects and remembers Bluetooth devices (Bluetooth, step 2). Not
linked or shipped: vergence-bluetooth talks to it on the system bus with our
own D-Bus client, and our pairing agent answers its questions from the
settings app's Bluetooth page, only while that page is open (through root's
vdm-bluetooth: see who may use it, below). The daemon
holds the link keys and hands mice and keyboards to the kernel's input
layer, so a paired one works at the login screen. PipeWire reaches paired
headphones through its own BlueZ plugin (libspa-bluetooth), also not ours.
The radio's switch does not need it (vergence-dm's bluetooth.rs, rfkill).

Why borrowed: our own would be HCI, L2CAP, the Security Manager's pairing
and keys, GATT, the HID profile, and for sound A2DP with its codecs: months
of protocol work where a mistake is a security hole.

Who may use it: BlueZ's D-Bus policy as shipped lets any local account call
it, one logged in over the network as well as the person at the machine, and
a keyboard paired by anyone types into the session on the screen. Wi-Fi had
the same shape (wpa_supplicant's socket open to a group) and got a root
helper (vdm-wifi); Bluetooth has the same answer in two parts:

- **Our D-Bus policy** (tools/linux/vergence-bluetooth.conf, installed in
  /etc/dbus-1/system.d so that it is read after BlueZ's) leaves to root:
  the agent manager, everything of an adapter (looking for devices,
  forgetting one, its filter), a device's `Pair` and `CancelPairing`, the
  admin policy, and setting an adapter's properties (Discoverable,
  Pairable, Powered).
- **vdm-bluetooth** (vergence-bluetooth's helper.rs), root's and kept by
  vdm, does those for an account vdm says has a session at the machine. The
  settings app sends it only Vergence's commands, each on a device's path
  (wire.rs); the conversation with BlueZ, the looking and the pairing agent
  last only while the page is open.

Left open to every account, because the session's sound service calls them
as the person (PipeWire's BlueZ plugin): reading BlueZ's objects, the media
and profile interfaces, a device's `Connect` and `Disconnect`, and setting a
device's or a transport's properties (the volume). What that leaves: any
local account can connect or disconnect a device already paired, mark one
trusted or blocked, and offer a sound endpoint. None of it pairs anything.
Members of the system's `bluetooth` group keep everything, as BlueZ's own
policy gives it: nobody is put in it by Vergence.

The cost: another desktop on the same machine that pairs devices as the
person (GNOME's or KDE's Bluetooth panel) is refused; `bluetoothctl` works
as root.

Review: a real pairing question of each kind (compare digits, type a code,
a PIN) on hardware; whether the agent should refuse `AuthorizeService` from
a trusted device while the page is open; and the policy again when BlueZ
adds an interface.

### Fonts and themes from the system

Read at run time (fontconfig names, the GTK theme name for X11 apps). Not
shipped by us.

## 3. Everything else

The rest of the 209 crates in THIRD-PARTY-NOTICES.md come in under the ones
above (mostly Smithay and the image decoders). They go when their parent
goes.
