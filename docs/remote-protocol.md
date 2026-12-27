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

Widths and heights are 1 to 16,384.

A viewer that wants the desktop of a session with no monitors at a size of
its own choosing, not its window's, runs `vergence-remote --desktop=1920x1080`
(640x400 to 8192x8192). The desktop is then that size at scale 1, Resize does
not change it, and the view is never drawn larger than it: the viewer enlarges
the picture. An older host passes over the option. `vergence-remote` tells the
session with Desktop, before Hello, on their own socket.

## Host to viewer

| Type | Message | Fields |
|---|---|---|
| 1 | Welcome | host str, count u16, then each screen: name str, width u32, height u32 (logical) |
| 2 | Frame | seq u32, width u32, height u32 (the view's pixels), scale f32, count u32 (at most 4,096), then each rectangle: x, y, w, h u32, encoding u8, length u32, data |
| 3 | Notice | text str (to show the person: "Ended from the desk") |
| 4 | Bye | reason str |
| 5 | Privacy | on u8: whether the desk is blanked now (the answer to Privacy; `0` when the curtain went) |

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
