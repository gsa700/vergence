#!/bin/bash
# The virtual machine's first program (run.py). It erases drives, so it runs
# nowhere else: as process 1, of a kernel started with run.py's word.
export PATH=/usr/bin
[ $$ = 1 ] || { echo "only in run.py's virtual machine" >&2; exit 1; }
mount -t proc proc /proc
grep -qw vergence.erase-vm /proc/cmdline || exit 1
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
mount -t tmpfs tmpfs /run
mount -t tmpfs tmpfs /tmp
exec 9<>/dev/ttyS1
stty raw -echo <&9

VDM=/usr/libexec/vergence/vdm
HELPER=/usr/libexec/vergence/vergence-server
LAST=
say() { echo "$*" >&9; echo "== $*"; }
host() { local a; echo "$*" >&9; read -r a <&9; [ "$a" = done ]; }
# A name, then the test.
check() {
    local name=$1; shift
    if "$@"; then say "PASS $name"; else say "FAIL $name (exit $LAST) $(tail -c 400 /tmp/said | tr '\n' ' ')"; fi
}
settle() { udevadm settle -t 10; }
appears() { local i; for i in $(seq 100); do [ -e "$1" ] && settle && return; sleep 0.1; done; return 1; }
goes() { local i; for i in $(seq 100); do [ -e "$1" ] || return 0; sleep 0.1; done; return 1; }
seq_of() { cat "/sys/block/$1/diskseq"; }
bytes_of() { echo $(($(cat "/sys/block/$1/size") * 512)); }
on_usb() { case $(readlink -f "$1") in */usb*) return 0 ;; esac; return 1; }
# The stick's name in the kernel, S, and its first volume's, V.
plug() {
    local i d
    S=
    host plug "$@" || return 1
    for i in $(seq 400); do
        for d in /sys/block/sd*; do on_usb "$d" && S=${d##*/}; done
        [ -n "$S" ] && [ "$(bytes_of "$S")" != 0 ] && [ -e "/dev/$S" ] && break
        sleep 0.1
    done
    V=${S}1
    settle
}
unplug() { host unplug "$1"; goes "/sys/block/$S"; settle; }
# DISK FORMAT NAME: the erase's root process alone, as vdm starts it.
erase() { $VDM disks-erase "$1" "$(seq_of "$1")" "$(bytes_of "$1")" "$2" "$3" >/tmp/said 2>&1; LAST=$?; }
ended() { [ "$LAST" = "$1" ]; }
# PARTITION KIND LABEL: it mounts, keeps a file, and its checker finds nothing.
sound() {
    local r
    appears "/dev/$1" && [ "$(blkid -p -o value -s LABEL "/dev/$1")" = "$3" ] && mount -t "$2" "/dev/$1" /mnt || return 1
    echo hello >/mnt/file.txt; umount /mnt
    mount -t "$2" "/dev/$1" /mnt || return 1
    [ "$(cat /mnt/file.txt)" = hello ]; r=$?
    umount /mnt
    [ $r = 0 ] && "fsck.$2" -n "/dev/$1" >/tmp/said 2>&1
}
table() { sfdisk -d "/dev/$1" 2>&1 | grep -q "label: $2" && sfdisk --verify "/dev/$1" 2>&1 | grep -q "No errors"; }

for m in xhci-pci usb-storage sd_mod virtio_pci virtio_scsi exfat vfat dm-crypt sdhci-pci mmc_block nls_iso8859-1 \
    nls_utf8 nls_cp437 loop fuse; do modprobe $m; done
udevd --daemon
udevadm trigger; settle
# The emulated card reader sometimes stalls for ten seconds or more, and what is
# plugged in meanwhile waits behind it.
for i in $(seq 600); do [ -e /sys/block/mmcblk0 ] && break; sleep 0.1; done
settle

ask() {
    setsid -c -w setpriv --reuid 1000 --regid 1000 --init-groups $HELPER server disks.erase "$S" "$(seq_of "$S")" \
        "$(bytes_of "$S")" "$1" "$2" </dev/tty2 >/tmp/said 2>&1
}
said() { grep -qF -- "$1" /tmp/said; }
start_vdm() {
    [ -e /dev/tty2 ] || mknod /dev/tty2 c 4 2
    $VDM >/tmp/vdm.log 2>&1 & DAEMON=$!
    appears /run/vdm/elevate
}

# Images, the whole way: vdm, a program that asks, the prompt, the yes. /boot.img
# is one a computer starts from; run.py starts one from stick p afterwards.
images() {
    local size run w
    cp /boot.img "/tmp/void live.img"; chown 1000:1000 "/tmp/void live.img"
    size=$(stat -c %s /boot.img)
    image="/tmp/void live.img"
    # [BYTES] with IMAGE and THEN for the program.
    write() {
        IMAGE=$image THEN=$then setsid -c -w setpriv --reuid 1000 --regid 1000 --init-groups $HELPER server disks.write \
            "$S" "$(seq_of "$S")" "$(bytes_of "$S")" "${1:-$size}" "${image##*/}" </dev/tty2 >/tmp/said 2>&1
        cat /tmp/said
    }
    first() { head -c "$1" "/dev/$S" | cmp -s - "$2"; }
    empty() { cmp -s -n 1048576 "/dev/$S" /dev/zero; }
    # The process that writes, W.
    writer() {
        local i p
        for i in $(seq 200); do
            for p in /proc/[0-9]*; do
                tr '\0' ' ' <"$p/cmdline" 2>/dev/null | grep -q disks-image-write && grep -q "^Seccomp:.2" "$p/status" \
                    && W=${p#/proc/} && return
            done
            sleep 0.05
        done
        return 1
    }
    then=
    start_vdm
    plug p; $VDM disks-erase "$S" "$(seq_of "$S")" "$(bytes_of "$S")" exfat "Old name"; appears "/dev/$V"
    write
    check "the prompt says which image, which drive and what it holds" said 'ASKED Write “void live.img”, 9.5 MB, to “QEMU QEMU HARDDISK”, 8 GB, connected by USB. Everything on it is lost. It now holds “Old name”'
    check "the image is written, compared and said to be safe to remove" said "ENDED yes: the image is on the drive, and it was read back and compared; it is safe to remove"
    check "the program hears how far it is" eval 'said "STEP Writing" && said "STEP Checking" && said "STEP Finishing"'
    check "it is on the stick" first "$size" /boot.img
    check "the old volume is not" test ! -e "/dev/$V"
    unplug p

    plug q
    write $((size + 1))
    check "a file of another size is refused" said "ENDED no: The image changed while you were asked. Nothing was changed on the drive."
    write 9000000000
    check "one larger than the drive is refused without a prompt" eval 'said "does not fit" && ! said ASKED'
    unplug q
    for d in /sys/block/sd*; do on_usb "$d" || S=${d##*/}; done
    write
    check "a disk inside the machine is refused without a prompt" eval 'said "ENDED no: only a USB drive" && ! said ASKED'
    check "nothing was written to it" cmp -n 100000000 "/dev/$S" /dev/zero
    plug r sector=4096; write
    check "sectors of 4096 are refused without a prompt" eval 'said "its sectors are larger" && ! said ASKED'
    unplug r

    # A file on a file system that no longer answers, which holds whoever closes it.
    plug s
    mkdir -p /tmp/gone; $HELPER stuck /tmp/gone image $size >/tmp/held 2>&1 & w=$!
    for i in $(seq 100); do grep -q HELD /tmp/held && break; sleep 0.1; done
    : >/tmp/said
    image=/tmp/gone/image write >/dev/null & run=$!
    for i in $(seq 200); do said ENDED && break; sleep 0.1; done
    cat /tmp/said
    check "an image on a file system a program answers for is refused" said "ENDED no: The image is where it cannot be read from safely."
    check "its process waits, and nothing for it" eval 'grep -qs disks-image-take /proc/[0-9]*/cmdline && ! grep -qs "disks-image.sd" /proc/[0-9]*/cmdline'
    check "vdm has finished with it" grep -q ImageAway /tmp/vdm.log
    kill -9 $w; wait $run; umount -l /tmp/gone
    unplug s

    plug t slow
    then=cancel write
    check "canceled: said so" said "ENDED no: Writing was canceled. What was on it is lost"
    check "the stick looks empty" empty
    check "nobody writes to it any more" eval '! grep -qs disks-image /proc/[0-9]*/cmdline'
    then=leave write
    check "the program goes away after the yes" eval 'said STARTED && ! said ENDED'
    writer
    cat "/proc/$W/status" >/tmp/status; ls -l "/proc/$W/fd" >/tmp/fds; cat /tmp/fds
    has() { grep -qE "$1" /tmp/status; }
    check "the writer is nobody, in no group" eval 'has "^Uid:.65534.65534.65534.65534" && has "^Gid:.65534.65534.65534.65534" && has "^Groups:[[:space:]]*$"'
    check "with no capability, under the filter" eval 'has "^CapEff:.0+$" && has "^CapPrm:.0+$" && has "^NoNewPrivs:.1"'
    check "it holds the drive, the image and a pipe" eval '[ $(grep -c -- "-> /dev/$S\$" /tmp/fds) = 2 ] && grep -q "3 -> /tmp/void live.img" /tmp/fds && grep -q "4 -> pipe" /tmp/fds && [ $(grep -c -- "->" /tmp/fds) = 5 ]'
    POWER=$($HELPER power sleep 2>&1); echo "power: $POWER"
    check "sleep waits for it" test "$POWER" = "no: a drive is being erased or written; try again when it is finished"
    goes "/proc/$W"; for i in $(seq 100); do grep -q Written /tmp/vdm.log && [ "$(grep -c ": Written" /tmp/vdm.log)" = 2 ] && break; sleep 0.1; done
    check "and it is finished all the same" test "$(grep -c ": Written" /tmp/vdm.log)" = 2
    check "and on the stick" first "$size" /boot.img
    then=cut write
    check "a file cut short meanwhile is said to" said "ENDED no: The image could not be read to its end. What was on it is lost"
    check "the stick looks empty again" empty
    cp /boot.img "$image"; then=
    write >/dev/null & run=$!
    writer; host unplug t; wait $run; cat /tmp/said
    check "pulled out: said so" said "ENDED no: The drive was unplugged before it was finished."
    goes "/sys/block/$S"; settle

    # The first process killed: the writer does not go on.
    plug u slow
    write >/dev/null & run=$!
    writer; kill -9 "$(sed -n "s/^PPid:.//p" "/proc/$W/status")"; wait $run; goes "/proc/$W"; cat /tmp/said
    check "the first process killed: the writer has ended, and it is said" eval '[ ! -d "/proc/$W" ] && said "ENDED no: It stopped unexpectedly"'
    ask exfat "Again"; cat /tmp/said
    check "it can be erased again" said "ENDED yes: the drive is erased"
    check "it is sound" sound "$V" exfat Again
    unplug u
    check "vdm runs on" test -d /proc/$DAEMON
    cat /tmp/vdm.log
}
start_udisks() {
    mkdir -p /run/dbus /run/udisks2 /run/media
    dbus-daemon --system --fork
    /usr/libexec/udisks2/udisksd --no-debug >/tmp/udisks.log 2>&1 &
    sleep 2
}

# What the session mounts when it is plugged in; and a volume this kernel cannot
# mount (by its mark a UFS, as on a FreeBSD installer), tried a few times only.
# A drive ejected with trash on it, while the session's automounter runs.
trash_left() {
    local at=/run/media/root/GOOD bin=/run/media/root/GOOD/.Trash-0
    is_mounted() { grep -q " $at exfat" /proc/mounts; }
    # WHAT [COMMAND in between]
    kept() {
        rm -f /tmp/go; mknod /tmp/go p
        drives-vm eject-kept "$at" "$1" <>/tmp/go >/tmp/kept 2>&1 & RUN=$!
        sleep 3; [ -z "$2" ] || eval "$2" >>/tmp/between
        echo >/tmp/go; wait $RUN; cat /tmp/between >>/tmp/kept; : >/tmp/between; cat /tmp/kept
    }
    told() { grep -qF -- "$1" /tmp/kept; }
    throw() {
        mkdir -p "$bin/files/film" "$bin/info"; head -c 300000 /dev/urandom >"$bin/files/film/a"
        echo x >"$bin/info/film.trashinfo"; echo keep >"$at/keep"
    }
    : >/tmp/between
    plug r again; sleep 3; throw
    kept empty 'is_mounted && echo still mounted'
    check "with trash on it a drive is let go of, and not mounted again by itself" eval 'told "kept true mounted false" && ! told "still mounted"'
    check "then mounted once more, emptied and ejected" eval 'told "$at stayed Some(0) Ok(true)" && ! is_mounted'
    goes "/sys/block/$S"
    check "and powered off" test ! -e "/sys/block/$S"
    unplug r; plug r again; sleep 3
    check "the trash is off it and the rest is there" eval '[ ! -e "$bin" ] && [ "$(cat "$at/keep")" = keep ]'
    throw; kept off '[ -e "/sys/block/$S" ] && echo left on'
    goes "/sys/block/$S"
    check "left on until its notice is closed, then powered off" eval 'told "left on" && [ ! -e "/sys/block/$S" ]'
    unplug r; plug r again; sleep 3
    kept empty 'unplug r'
    check "pulled out meanwhile, that is said" told "not mounted: it is not plugged in any more."
    plug r again; sleep 3
    kept empty 'unplug r; plug r again; sleep 3'
    check "plugged in again it is another drive, left mounted" eval 'told "not plugged in any more" && is_mounted && [ -e "$bin/files/film/a" ]'
    umount "$at"; unplug r
}

mounts() {
    local tries
    tries() { grep -c "could not be mounted" /tmp/said; }
    start_udisks
    plug r; erase "$S" exfat GOOD; unplug r
    plug q
    echo 'start=2048, type=a5' | sfdisk -q "/dev/$S"; settle; appears "/dev/$V"
    printf '\031\001\124\031' >/tmp/mark
    { head -c 66908 /dev/zero; cat /tmp/mark; } >"/dev/$V"; sync
    unplug q
    drives-vm automount 280 >/tmp/said 2>&1 &
    sleep 2
    plug q again
    check "it is taken for a UFS" test "$(blkid -p -o value -s TYPE "/dev/$V")" = ufs
    sleep 20
    check "in twenty seconds it is tried two or three times ($(tries))" eval '[ "$(tries)" -ge 2 ] && [ "$(tries)" -le 3 ]'
    BAD=$S
    plug r again
    sleep 3
    check "a good drive plugged in meanwhile is mounted" grep -q ' /run/media/root/GOOD exfat' /proc/mounts
    umount /run/media/root/GOOD; unplug r
    sleep 70
    check "then no more ($(tries))" eval '[ "$(tries)" = 4 ] && said "left alone now"'
    S=$BAD; unplug q; plug q again; sleep 4
    check "plugged in again, it is tried again ($(tries))" test "$(tries)" -gt 4
    unplug q
    trash_left
    while read -r l; do say "     $l"; done </tmp/said
}

if grep -qw vergence.part=mounts /proc/cmdline; then
    mounts
    echo over >&9
    sleep 100
fi
if grep -qw vergence.part=image /proc/cmdline; then
    images
    sync
    echo over >&9
    sleep 100
fi

# Erased, and what others make of it.
plug a; erase "$S" exfat "MY PHOTOS"
check "a stick is erased as exFAT" ended 0
check "it mounts, keeps a file and is sound" sound "$V" exfat "MY PHOTOS"
check "with the older table, which cameras read" table "$S" dos
erase "$S" fat32 CAMERA
check "the same stick is erased as FAT32" ended 0
check "it is sound" sound "$V" vfat CAMERA
check "with the older table" table "$S" dos

# Another drive in its place.
OLD=$(seq_of "$S"); SIZE=$(bytes_of "$S")
unplug a; plug a again
$VDM disks-erase "$S" "$OLD" "$SIZE" exfat X >/tmp/said 2>&1; LAST=$?
check "the same stick plugged in again is another drive" ended 42
$VDM disks-erase "$S" "$(seq_of "$S")" $((SIZE - 512)) exfat X >/tmp/said 2>&1; LAST=$?
check "another size is another drive" ended 42
check "it was left as it was" sound "$V" vfat CAMERA

# In use.
mount -t vfat "/dev/$V" /mnt; erase "$S" exfat X
check "a mounted stick is refused" ended 42
umount /mnt
unshare -m bash -c "mount -t vfat /dev/$V /mnt && touch /tmp/up && read -r <>/run/hold$(mknod /run/hold p)" & HOLD=$!
appears /tmp/up; erase "$S" exfat X
check "one mounted where vdm cannot see it is refused by the kernel" ended 43
echo >/run/hold; wait $HOLD
check "it was left as it was" sound "$V" vfat CAMERA
erase "$S" exfat FREE
check "free again, it is erased" ended 0

# Open to others, which O_EXCL does not see.
appears "/dev/$V"
losetup /dev/loop0 "/dev/$V"; mount -t exfat /dev/loop0 /mnt; echo kept >/mnt/kept
check "a volume is mounted through a loop device" grep -q "^/dev/loop0 /mnt" /proc/mounts
erase "$S" exfat X
check "and refused" ended 42
check "and is as it was" test "$(cat /mnt/kept)" = kept
umount /mnt; losetup -d /dev/loop0; settle
losetup /dev/loop0 "/dev/$S"
check "a loop device stands on the whole stick" test -e /sys/block/loop0/loop/backing_file
erase "$S" exfat X
check "refused" ended 42
losetup -d /dev/loop0; settle
exec 7<>"/dev/$V"; echo late >&7; erase "$S" exfat X
check "a program that has the volume open: refused" ended 43
exec 7>&-; settle
exec 7<>"/dev/$S"; erase "$S" exfat X
check "a program that has the drive open: refused" ended 43
exec 7>&-; settle; erase "$S" exfat FREE
check "closed again, it is erased" ended 0
check "it is sound" sound "$V" exfat FREE

# A program with a folder open on a file system that no longer answers.
mkdir -p /tmp/gone; "$HELPER" stuck /tmp/gone >/tmp/held 2>&1 & GONE=$!
for i in $(seq 100); do grep -q HELD /tmp/held && break; sleep 0.1; done
check "a file system no longer answers" grep -q HELD /tmp/held
$VDM disks-erase "$S" "$(seq_of "$S")" "$(bytes_of "$S")" exfat GONE >/tmp/said 2>&1 & RUN=$!
goes "/proc/$RUN"
check "it does not hold an erase" test ! -d "/proc/$RUN"
kill -9 $GONE
wait $RUN; LAST=$?
check "which is done" ended 0
umount -l /tmp/gone

# Encrypted.
appears "/dev/$V"
echo -n secret >/tmp/key
cryptsetup luksFormat -q --pbkdf pbkdf2 --pbkdf-force-iterations 1000 "/dev/$V" /tmp/key >/tmp/said 2>&1
cryptsetup open "/dev/$V" vault --key-file /tmp/key >>/tmp/said 2>&1
check "an encrypted volume was made and opened" test -e "/sys/block/$S/$V/holders/dm-0"
erase "$S" exfat X
check "an open encrypted volume is refused" ended 42
cryptsetup close vault; settle; erase "$S" exfat PLAIN
check "a closed one is erased" ended 0
check "nothing of it is left" sound "$V" exfat PLAIN
unplug a

plug b sector=4096; erase "$S" exfat BIG
check "a stick with sectors of 4096 is erased" ended 0
check "it is sound" sound "$V" exfat BIG
unplug b

plug k badread=0; erase "$S" exfat X
check "a first sector that cannot be read is not called in use" ended 51
unplug k

plug h size=3000; erase "$S" exfat HUGE
check "a drive of 3 TB is erased" ended 0
check "it is sound" sound "$V" exfat HUGE
check "with a GPT" table "$S" gpt
unplug h

# What must never be touched.
for d in /sys/block/sd*; do on_usb "$d" || IN=${d##*/}; done
check "there is a disk inside the machine" test -n "$IN"
erase "$IN" exfat X
check "a disk inside the machine is refused" ended 42
check "nothing was written to it" cmp -n 100000000 "/dev/$IN" /dev/zero
plug c readonly; erase "$S" exfat X
check "a stick that can only be read is refused" ended 42
unplug c

appears /dev/mmcblk0; erase mmcblk0 exfat CARD
check "a memory card is erased" ended 0
check "it is sound" sound mmcblk0p1 exfat CARD
check "with the older table" table mmcblk0 dos

# Things going wrong halfway.
plug d bad=4096; erase "$S" exfat X
check "a stick that stops taking writes is said to" ended 50
check "it names no volume" test ! -e "/dev/$V"
unplug d
plug e; erase "$S" exfat OLD; unplug e; plug e again slow
$VDM disks-erase "$S" "$(seq_of "$S")" "$(bytes_of "$S")" exfat X >/tmp/said 2>&1 & RUN=$!
W=
for i in $(seq 200); do
    read -r W _ <"/proc/$RUN/task/$RUN/children"
    [ -n "$W" ] && grep -q "^Seccomp:.2" "/proc/$W/status" && break
    sleep 0.02
done
cat "/proc/$W/status" >/tmp/status; ls -l "/proc/$W/fd" >/tmp/fds
has() { grep -qE "$1" /tmp/status; }
check "the writer is nobody" has "^Uid:.65534.65534.65534.65534"
check "in no group" eval 'has "^Gid:.65534.65534.65534.65534" && has "^Groups:[[:space:]]*$"'
check "with no capability" eval 'has "^CapEff:.0+$" && has "^CapPrm:.0+$"'
check "under the filter, for good" eval 'has "^Seccomp:.2" && has "^NoNewPrivs:.1"'
check "it holds the drive and nothing else" eval '[ $(grep -c -- "->" /tmp/fds) = 3 ] && [ $(grep -c -- "-> /dev/$S\$" /tmp/fds) = 2 ]'
host unplug e; wait $RUN; LAST=$?
check "a stick pulled out halfway is said to be unplugged" ended 49
goes "/sys/block/$S"; settle
plug e again
check "plugged in again it names no volume" test ! -e "/dev/$V"
erase "$S" exfat AGAIN
check "it can be erased again" ended 0
check "it is sound" sound "$V" exfat AGAIN
unplug e

plug i slow
$VDM disks-erase "$S" "$(seq_of "$S")" "$(bytes_of "$S")" exfat X >/tmp/said 2>&1 & RUN=$!
W=
for i in $(seq 400); do
    read -r W _ <"/proc/$RUN/task/$RUN/children"
    [ -n "$W" ] && grep -q "^Seccomp:.2" "/proc/$W/status" && break
    sleep 0.02
done
check "the writer is at work" test -d "/proc/$W"
kill -9 $RUN; wait $RUN; goes "/proc/$W"
check "the first process killed: the writer does not go on" test ! -d "/proc/$W"
unplug i

# The whole way: vdm running, a program that asks, the prompt, the yes.
start_vdm
LAST=
plug f; erase "$S" exfat "Old name"; appears "/dev/$V"
ask exfat "Été 2026"; cat /tmp/said
check "the prompt says which drive, its size and what it holds" said 'ASKED Erase “QEMU QEMU HARDDISK”, 8 GB, connected by USB, and make one empty exFAT volume named “Été 2026”. Everything on it is lost. It now holds “Old name”'
check "the program is told when it is erased" said "ENDED yes: the drive is erased"
check "it is sound" sound "$V" exfat "Été 2026"
mount -t exfat "/dev/$V" /mnt; ask exfat X; umount /mnt; cat /tmp/said
check "in use: told without a prompt" eval 'said "is still in use" && ! said ASKED'
unplug f
plug g slow; ask exfat SLOW & RUN=$!
for i in $(seq 100); do [ "$(grep -c begun /tmp/vdm.log)" = 2 ] && break; sleep 0.1; done
POWER=$($HELPER power sleep 2>&1); echo "power: $POWER"
check "sleep waits for an erase" test "$POWER" = "no: a drive is being erased or written; try again when it is finished"
host unplug g; wait $RUN; cat /tmp/said
check "pulled out: the program is told" said "ENDED no: The drive was unplugged before it was finished."
check "vdm runs on" test -d /proc/$DAEMON
cat /tmp/vdm.log

# udisks, as the session uses it.
start_udisks
drives() { drives-vm "$@" >/tmp/said 2>&1; LAST=$?; cat /tmp/said; }
at() { sed -n "s|^/dev/$1 \([^ ]*\) .*|\1|p" /proc/mounts; }
plug l; erase "$S" exfat FIRST
drives made "$S" exfat FIRST
check "a volume just made is mounted, under its name" test "$(at "$V")" = /run/media/root/FIRST
drives eject /run/media/root/FIRST
check "ejected: no longer mounted" test -z "$(at "$V")"
unplug l; plug l again
drives made "$S" exfat FIRST; umount /run/media/root/FIRST
erase "$S" fat32 SECOND
drives made "$S" vfat SECOND
check "erased again, it has the new name and not the old" test "$(at "$V")" = /run/media/root/SECOND
drives eject-drive "$S"
check "the whole drive is let go of" eval 'said "Ok(())" && [ -z "$(at "$V")" ]'
unplug l; plug l again
drives eject-drive "$S"
check "and with nothing mounted" said "Ok(())"
unplug l

# A slow stick: 1 MB/s.
plug m; erase "$S" exfat SLOW; unplug m; plug m again slow
drives made "$S" exfat SLOW
SLOW=$(at "$V")
VERGENCE_SLOW_DRIVE=$SLOW files-tests --ignored --nocapture --exact ops::tests::a_slow_drive_keeps_up_with_a_copy >/tmp/said 2>&1; LAST=$?
grep waited /tmp/said
check "a copy is done when the stick has it" ended 0
# More than it writes in the thirty seconds an eject used to have.
head -c 45000000 /dev/urandom >"$SLOW/late"
SUM=$(cksum <"$SLOW/late")
drives eject "$SLOW"
check "an eject waits for what is still to be written" eval 'said "Ok(true)" && [ "$(sed "s/.*after \([0-9]*\) s/\1/" /tmp/said)" -gt 32 ]'
unplug m; plug m again
drives made "$S" exfat SLOW
check "and all of it is there" test "$(cksum <"$SLOW/late")" = "$SUM"
check "and it is sound" eval 'umount "$SLOW"; fsck.exfat -n "/dev/$V" >/tmp/said 2>&1'
unplug m

# Pulled out in the middle of a copy: what is said to be whole is.
plug n; erase "$S" exfat PULLED; unplug n; plug n again slow
drives made "$S" exfat PULLED
AT=$(at "$V"); mkdir -p /tmp/from
for i in $(seq 101 130); do head -c 3000000 /dev/urandom >"/tmp/from/$i"; done
VERGENCE_SLOW_DRIVE=$AT VERGENCE_SLOW_FROM=/tmp/from files-tests --ignored --nocapture --exact report::tests::a_pulled_drive_is_told_of >/tmp/said 2>&1 & RUN=$!
sleep 50; unplug n; wait $RUN; LAST=$?
grep said: /tmp/said
check "a stick pulled out too early is said" said '“PULLED” was pulled out too early. “1'
WHOLE=$(sed -n 's/.*The \([0-9]*\) items before are whole.*/\1/p' /tmp/said)
check "some of it was on the stick by then" test "${WHOLE:-0}" -gt 2
umount -l "$AT" 2>/dev/null
plug n again; mount -t exfat "/dev/$V" /mnt
BAD=0; for i in $(seq 101 $((100 + ${WHOLE:-0}))); do cmp "/tmp/from/$i" "/mnt/$i" || BAD=$((BAD + 1)); done
check "what is said to be whole is ($WHOLE, bad $BAD)" test "$BAD" = 0
umount /mnt
unplug n
echo over >&9
sleep 100
