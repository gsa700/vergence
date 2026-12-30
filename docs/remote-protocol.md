# Vergence Remote protocol, version 4

The stream between a viewer and a Vergence host (remote milestone 1). The reference implementation is
`crates/vergence-remote` (proto.rs, lz.rs); this document is the contract
for anyone writing a viewer of their own.

## Transport

The viewer runs `ssh <host> vergence-remote`; the program's standard input
and output are the channel. SSH does the authentication, the encryption and
the host-key check; WireGuard, when used, is only the network path under
SSH. Nothing listens on the network.

On the host, `vergence-remote` reaches the session's socket in
`$XDG_RUNTIME_DIR` (its owner only). The installed `vergence-remote` started
under the system's sshd (root's), and not from inside the session, is let in
at once; any other program that reaches the socket is asked about at the
host's desk after its Hello, before it sees the screen, and is refused where
nobody can answer (the screen locked, a session with no monitors). Refused,
it gets Bye with the reason.

Two limits of that check. Only root can see which program a process of
root's runs, so the host asks vdm whether it is sshd. Where vdm does not run,
or is an older one, a process of root's that is called sshd is taken for it
(a machine with nobody at it could not be reached otherwise), and a program
of the user's that may use `sudo` can pose as one. And a program that can
write the user's `authorized_keys` can log in by SSH as the person does, with
vdm or without.

## The stream

Each side first sends 8 bytes: `VRMT` and the version as a u32. A side that
reads another version ends the stream. Then messages, each:

| Field | Size | |
|---|---|---|
| type | u8 | per direction, below |
| length | u32 | the body's length; at most 128 MiB |
| body | length | the fields, below |

All numbers are big-endian. `str` is a u16 length and that many bytes of
UTF-8. `f32` is IEEE 754 and must be finite. A body must hold exactly its
fields: shorter or longer is an error, as is an unknown type.

## Viewer to host

| Type | Message | Fields |
|---|---|---|
| 1 | Hello | name str (shown on the host's Dockworker tile), width u32, height u32 (the viewer's pixels), screen str (empty: the host's main screen), scale f32 (the viewer's own, 0.5 to 4: a session the host starts for it, with no monitors, is made at that size and scale) |
| 2 | Resize | width u32, height u32 |
| 3 | Ack | seq u32: frame `seq` is applied. Every frame is acknowledged, in order, as soon as it is |
| 4 | Key | code u32 (Linux evdev key code), pressed u8 |
| 5 | Pointer | x f32, y f32, in the view's pixels |
| 6 | Button | code u32 (evdev: 0x110 left, 0x111 right, 0x112 middle), pressed u8 |
| 7 | Scroll | dx f32, dy f32 |
| 8 | Bye | (none) |
| 9 | Privacy | on u8: blank the host's desk (its monitors locked behind a curtain while this viewer goes on), or lift it |
| 10 | Locks | caps u8, num u8: the viewer's Caps Lock and Num Lock; the host sets its own to match |
| 11 | Desktop | width u32, height u32: not a viewer's to send; see below |
| 13 | Clip | the shared clipboard; see below |
| 14 | Files | ticket u64, gives u8: not a viewer's to send; see Files below |
| 15 | LogOut | (none): the session's own Log Out dialog, please; only after Outdated said that it can be had |
| 16 | OwnPointer | (none): the viewer's own pointer shows the shape; only after Shape. See below |
| 17 | Sharp | (none): not a viewer's to send; see below |

Widths and heights are 1 to 16,384.

A viewer that wants the desktop of a session with no monitors at a size of
its own choosing, not its window's, runs `vergence-remote --desktop=1920x1080`
(640x400 to 8192x8192). The desktop is then that size at scale 1, Resize does
not change it, and the view is never drawn larger than it: the viewer enlarges
the picture. An older host passes over the option. `vergence-remote` tells the
session with Desktop, before Hello, on their own socket.

With `--sharp` as well, that size is the desktop's room, and the desktop is
drawn with the pixels of the viewer's window: 1920x1080 in a window 2,880 wide is
at scale 1.5. Resize then changes the scale, never the room; a window smaller
than the size has it at scale 1, and a smaller view. The session is told with
Sharp, after Desktop; one that does not know it is asked again without, and an
older host passes over the option: both draw it at scale 1.

## Host to viewer

| Type | Message | Fields |
|---|---|---|
| 1 | Welcome | host str, count u16, then each screen: name str, width u32, height u32 (logical) |
| 2 | Frame | seq u32, width u32, height u32 (the view's pixels), scale f32, count u32 (at most 4,096), then each rectangle: x, y, w, h u32, encoding u8, length u32, data |
| 3 | Notice | text str (to show the person: "Ended from the desk") |
| 4 | Bye | reason str; `logged out`: a session with no monitors was logged out of, and the viewer's window closes |
| 5 | Privacy | on u8: whether the desk is blanked now (the answer to Privacy; `0` when the curtain went) |
| 6 | Clip | the shared clipboard; see below. Only to a viewer that runs `vergence-remote --clipboard` |
| 7 | Outdated | log_out u8: the session is older than the Vergence installed there, and whether LogOut can be asked for. Only to a viewer that runs `vergence-remote --session-age` |
| 8 | LoggedOut | (none): the session ended after LogOut and is gone; a new connection gets a new one |
| 9 | Shape | shape u16: the pointer's shape there. Only to a viewer that runs `vergence-remote --pointer` |

## One pointer

A viewer started inside a session that is itself being viewed runs
`vergence-remote --from=ID,ID...`: that session's number and those of the
sessions viewing it (sixteen hex digits each, random). The host refuses one
that brings its own number, with a Notice and Bye: the picture would be in
itself. An older host passes over the option, and shows it.

The person's own pointer is over the picture already, and is never late: one
drawn in the picture as well would lie under it. A viewer that runs
`vergence-remote --pointer` is told the shape with Shape after Welcome (an
older host passes over the option, and an older session never says it), and
answers OwnPointer if it shows the shape itself. Shape then comes at each
change, and the picture leaves the pointer out for as long as it is where this
viewer last put it. Moved by somebody else, there or in another viewer, it is
drawn again, until this viewer next moves it.

The numbers are the cursor-shape protocol's (wp_cursor_shape_device_v1). 0 is no
pointer to show here: a program there hid it, or draws a picture of its own,
which has no number and is drawn in the view.

## A session older than what is installed

An update does not replace a running session, and one with no monitors goes on
when its viewer goes. A viewer that runs `vergence-remote --session-age` is
told so after Welcome with Outdated; an older host passes over the option. It
is `vergence-remote` that finds this out, since it is always the installed
version, and it that answers LogOut: it asks the session to show its Log Out
dialog, in the picture, where the person answers it. The session sees neither
message, so one from before them is served too. Where the dialog cannot be had,
Outdated comes again with `log_out` 0. A session on monitors is not logged out
of from afar: its Outdated says 0 from the start.

Before the stream ends, LoggedOut says that the session was left that way, once
its server is gone. The viewer may then connect again at once.

## Frames

The host's server draws the screen at the viewer's size and scale (the view
fits the screen into the viewer's pixels; `scale` says how much), and sends
the rectangles that changed since the last frame the viewer acknowledged.
The viewer keeps one picture, RGBA, the view's size, starting as all zeros;
a frame of another size starts a new picture of zeros. The host sends only
pixels that differ from what it has sent, so a first frame is everything
that is not zero.

A frame is applied whole or not at all: every rectangle must lie inside the
view and decode to exactly `w * h * 4` bytes, or the frame is refused.

Flow: the host may have several frames on their way (8 at the most), as many
as the link carries without a line forming, which it judges by how long the
Acks take; so a viewer reads frames as they come and acknowledges each. Until
there is room for the next frame, what changes is merged into it. A slow
viewer gets fewer, larger frames, not a queue.

## Encodings

| Value | Encoding |
|---|---|
| 0 | Raw: `w * h * 4` bytes of RGBA, rows from the top |
| 1 | LZ: the same bytes compressed as one block in LZ4's block format |

The LZ4 block format: sequences, each a token byte (high four bits the
literals' count, low four the match length minus 4; 15 means more length
bytes follow, each added, a byte under 255 ending them), the literals, a
two-byte little-endian offset (1 to 65,535 back), and the match's extra
length bytes. The last sequence is literals only. A decoder must check
every length and offset and must produce exactly `w * h * 4` bytes.

## The clipboard

What is copied on one computer can be pasted on the other: text, and pictures
as PNG. A copy sends only the news of itself; the contents cross when a
program pastes. The messages are the same both ways, a Clip whose body starts
with its own kind:

| Kind | Message | Fields |
|---|---|---|
| 1 | Share | on u8: 0 no, 1 yes, 2 yes, and files with it |
| 2 | Offer | offer u32, text u8, picture u8, copy u64, seen u32: the clipboard there changed, and what is on it now (neither: nothing); the copy's mark; the last offer heard from the other side |
| 3 | Ask | id u32, offer u32, what u8 (1 text, 2 picture, 3 the list of copied files): the contents of that offer, as `id` |
| 4 | Piece | id u32, then the next 1 to 32,768 bytes, to the message's end |
| 5 | Heard | id u32: one more Piece was passed on |
| 6 | End | id u32, why u8: 0 all of it came, 1 too large, 2 no longer there, or not to be had now |
| 7 | Stop | id u32: whoever asked no longer wants it |
| 8 | Offer, with files | as Offer, then files u8: 1 copied, 2 cut |
| 9 | AskFiles | id u32, offer u32, ticket u64: the files of that offer, on a connection of their own |
| 10 | Ready | id u32: from the host, the files the viewer asked for as `id` may be fetched |

A viewer runs `vergence-remote --clipboard`; an older host passes over the
option. A host that shares its clipboard says Share after Welcome, and until
it has, the viewer sends no Clip. The viewer answers with Share when the
person wants the clipboard shared, and says it again when that changes.

The clipboard says of a copy from the other computer that it is from there
(`x-vergence-copy/elsewhere`), so that nobody takes a path in it for a file here.
A copy keeps its mark, a random number, on every computer it is shared with:
one that is on the clipboard already has come back round (two computers that
view each other, or one that views itself) and is passed over. When both
copied at once the host's copy stands: it passes over an Offer whose `seen` is
not its own last one.

Text is UTF-8, at most 16 MiB, and a picture at most 64 MiB. What is larger is
answered with End alone, never cut short. A side takes pieces only for an Ask
of its own, up to that limit. The giver starts with 2 pieces on their way
unheard and has 32 at the most: more while they are heard about as soon as the
quickest was, fewer once they are not, so that the picture on the same
connection does not wait behind a long line. At most 4 are under way each way.
Whoever asked says Stop when no Piece came for 20 seconds. What either side
has not read of the other's Clips is not kept for it without end: no more
Pieces are sent past 64 waiting, and nothing past 1,024.

A viewer reads and sets its own computer's clipboard only while its window has
the keyboard. The host gives nothing while its session is locked (but behind
Privacy's curtain it does), and what is on its way then stops. What either had from the other goes when sharing
is turned off or the connection ends.

Kinds 8 to 10, and 3 in Ask, are sent only to a side whose Share said 2: an
older one would end the connection at them.

## Files

Copied files go from one computer to the other on an SSH connection of their
own, `ssh <host> vergence-remote --files`, one for each paste, always opened by
the viewer. Offer says that there are files; the list of them (each item's name,
and the size of all in it, at most 16 MiB) is asked for as text is. The files
are asked for with AskFiles, whose ticket is a random number of the asker's:

- pasted at the viewer: the viewer sends AskFiles, the host answers with Ready
  (or End), and the viewer opens the connection;
- pasted at the host: the host sends AskFiles, and the viewer opens the
  connection, or answers with End.

What is asked for is given by the clipboard's rules above: the viewer's only
while its window has the keyboard, the host's not while its session is locked.
At most 4 are agreed on or under way for one viewer, and a ticket whose
connection has not come after 2 minutes is good no more. The viewer passes on
no Clip before it has a first Frame to show, says of each copy that it is going
on, and once the person has stopped one of what was copied there, answers End
to every AskFiles until something else is copied.
A copy that has begun goes on when that changes; it ends when sharing is turned
off and with the picture's connection.

Each side sends the 4 bytes `VRMF` and the files' version, u32, now 1. Then
messages as above, at most 32,768 bytes long:

| From | Type | Message | Fields |
|---|---|---|---|
| viewer | 1 | Open | ticket u64, gives u8: whether the files go from the viewer to the host |
| host | 2 | Go | none: the ticket is good |
| the side that gives | 3 | Piece | the next 1 to 32,768 bytes |
| the other | 4 | Heard | none: one more Piece was passed on |
| the side that gives, then the other | 5 | End | none: that was all; and in answer, all of it was passed on |
| either | 6 | Bye | the reason, UTF-8 to the message's end: over before the end |
| either | 7 | Still | none: still there; every 15 seconds once Go was said, whatever else goes |

A computer that is gone closes no connection. The host ends the copy once
nothing at all has come from the viewer for 60 seconds; the viewer leaves the
same to its `ssh` (`ServerAliveInterval`).

The bytes are the stream of entries that crates/vergence-archive's stream.rs
describes. It says itself where it ends, and is checked by the program that
pastes, not on the way. The giver starts with 2 pieces on their way and has 128
at the most (4 MiB), counted as the clipboard's are: fewer once a line forms, in
which the picture waits too, though on another connection.

On the host, `vergence-remote` shows the ticket to the session (Files, on their
own socket), which takes it once, from the address of the viewer it was agreed
on with, and hands over the pipe to the program there beside its Welcome. What
goes through it does not pass through the server.

## Sound

The far computer's sound is a stream of its own, on an SSH connection of its
own: `ssh <host> vergence-remote --sound`, run once the picture's Welcome has
come. (On the picture's connection it would wait behind every large frame.)
The host sends it only while a viewer from the same address has the session's
picture, and says Bye when that one goes or is ended from the desk.

Each side sends the 4 bytes `VRMS` and the sound's version, u32, now 1. A host
from before there was sound passes over the option and answers with `VRMT`:
there is no sound to be had from it. Then messages as above, at most 65,536
bytes long.

| From | Type | Message | Fields |
|---|---|---|---|
| host | 1 | Block | seq u32, then samples: 48 kHz, two channels interleaved, 16-bit little-endian, 10 ms to a block |
| host | 2 | Quiet | none: silence until the next Block |
| host | 3 | Bye | the reason, UTF-8 to the message's end |
| viewer | 1 | Heard | seq u32: every Block up to it has come |

Nothing is sent while the computer is silent. The host leaves sound out while
50 blocks (half a second) are on their way unheard, so a slow link gives gaps,
not sound that is ever later.

## Changes

Version 1 (2026-11-23): the first.

Version 2 (2026-11-23): Privacy both ways (blanking the desk).

Version 3 (2026-11-23): Locks (the lock keys kept in step).

Version 4 (2026-11-23): Hello carries the viewer's scale.

With no session of the person's running and Vergence Remote on in their
settings, the host starts one with no monitors before answering (remote
milestone 1, step 6); the viewer sees nothing different but the wait.
