#!/bin/bash
# Builds the live image: Void Linux with Vergence, started from a USB stick
# straight into the desktop. Void's own void-mklive makes it, from Void's
# package repository and Vergence's signed one; no package is changed.
#
#   sudo tools/live-image/build.sh [--lab KEYFILE] [--packages DIR] [WORKDIR]
#
# WORKDIR (default: /var/tmp/vergence-live-image) holds void-mklive, the
# packages fetched and out/, where the image and its checksum land. A rebuild
# fetches only what changed. Needs a Void Linux machine (x86-64), git, about
# 12 GB of room there, and root (it mounts and changes root into the image).
#
# --lab KEYFILE: an image for testing, never to be published: an ssh server,
# and KEYFILE (public keys) let in as the live account.
#
# --packages DIR: a repository on this computer (xbps-rindex -a) that is asked
# before Vergence's own, to try packages that are not published. For testing
# too: the image itself still updates from the published ones.
set -euo pipefail
PATH=/usr/bin:/usr/sbin:/bin:/sbin
export PATH
umask 022

# void-mklive at one commit: a rebuild uses the same tool, and the two
# changes made to it below find what they expect.
MKLIVE=https://github.com/void-linux/void-mklive
MKLIVE_COMMIT=92e580a
VOID=https://repo-default.voidlinux.org/current
OURS=https://gsa700.github.io/vergence-repo/current
KEY=20:9f:56:80:a5:63:e3:f1:dd:71:07:76:fb:a9:f2:02.plist

here=$(cd "$(dirname "$0")" && pwd)
lab=
packages=
while [ $# -gt 0 ]; do
    case $1 in
        --lab)
            [ -s "${2:-}" ] || { echo "build.sh: --lab needs a file of public keys" >&2; exit 2; }
            lab=$(readlink -f "$2")
            shift 2 ;;
        --packages)
            [ -s "${2:-}/x86_64-repodata" ] || { echo "build.sh: --packages needs a folder with x86_64-repodata" >&2; exit 2; }
            packages=$(readlink -f "$2")
            shift 2 ;;
        -*) echo "build.sh: no option $1" >&2; exit 2 ;;
        *) break ;;
    esac
done
work=${1:-/var/tmp/vergence-live-image}
[ "$(id -u)" = 0 ] || { echo "build.sh: run it as root" >&2; exit 1; }
mkdir -p "$work/out" "$work/cache"
work=$(cd "$work" && pwd)
mk=$work/void-mklive
inc=$work/include

[ -d "$mk/.git" ] || git clone -q "$MKLIVE" "$mk"
git -C "$mk" checkout -q -f "$MKLIVE_COMMIT"
# xbps knows a key by its fingerprint, which is the name it must have there.
cp "$here/vergence-repo-key.plist" "$mk/keys/$KEY"

# void-mklive makes the live account at boot, in groups of its own choosing,
# and names the computer. Vergence's seat needs the group _seatd.
adduser=$mk/dracut/vmklive/adduser.sh
sed -i -e 's/-G audio,video,wheel /-G audio,video,wheel,_seatd /' -e 's/echo void-live /echo vergence-live /' "$adduser"
grep -q 'wheel,_seatd ' "$adduser" && grep -q 'echo vergence-live ' "$adduser" \
    || { echo "build.sh: void-mklive's adduser.sh is not as expected" >&2; exit 1; }
# It also lets the live account's programs do anything as root, unasked: with
# an installer in the image, that is erasing a disk. sudo asks for the password
# in the note on the desktop, and polkit goes by its own rules.
sed -i -e 's/NOPASSWD: ALL/ALL/' -e 's/return polkit.Result.YES;/return polkit.Result.NOT_HANDLED;/' "$adduser"
grep -q 'ALL=(ALL:ALL) ALL"' "$adduser" && grep -q 'Result.NOT_HANDLED' "$adduser" && ! grep -qE 'NOPASSWD|Result.YES' "$adduser" \
    || { echo "build.sh: void-mklive's adduser.sh is not as expected" >&2; exit 1; }
# Void makes D-Bus's number for a computer when D-Bus is installed, which was
# here (postsetup.sh takes it out): each live session makes its own.
printf '\nchroot ${NEWROOT} dbus-uuidgen --ensure=/var/lib/dbus/machine-id\n' >> "$adduser"
# The installer reads the whole image once and compares, before it erases anything.
sed -i 's|^    chmod 444 "$IMAGEDIR/LiveOS/squashfs.img"$|&\n    (cd "$IMAGEDIR/LiveOS" \&\& sha256sum squashfs.img > squashfs.img.sha256) \|\| die "No checksum"|' "$mk/mklive.sh"
grep -q 'squashfs.img.sha256' "$mk/mklive.sh" || { echo "build.sh: void-mklive's mklive.sh is not as expected" >&2; exit 1; }

# -M asks the server: this computer may never have used the repository, or
# have an older list of it.
version=$(xbps-query -M -i ${packages:+--repository="$packages"} --repository="$OURS" -p pkgver vergence-core) || version=
version=${version#vergence-core-}
version=${version%_*}
[ -n "$version" ] || { echo "build.sh: no vergence-core in $OURS" >&2; exit 1; }

# ---- laid over the image ----
rm -rf "$inc"
mkdir -p "$inc"/etc/{skel/Desktop,vergence,xbps.d,alsa/conf.d,wpa_supplicant,dracut.conf.d,plymouth} "$inc/var/lib/vdm"
chmod 700 "$inc/var/lib/vdm"
: > "$inc/var/lib/vdm/login-screen"
echo anon > "$inc/var/lib/vdm/autologin"
echo "repository=$OURS" > "$inc/etc/xbps.d/20-vergence.conf"
# No locking by itself: the live account's password is void-mklive's, and a
# person who does not know it would be shut out. Lock still works by hand.
cat > "$inc/etc/vergence/desktop.toml" <<'EOF'
[lock]
after = 0
screens-off = false
before-sleep = false
EOF
# What the installer goes by (crates/vergence-install/src/source.rs).
[ -n "$lab" ] && kind=lab || kind=release
echo "kind=$kind" > "$inc/etc/vergence/live-image"
# void-mklive's names its own installer, and a sudo that asks for nothing.
printf 'Vergence, running from a USB stick, on Void Linux.\nAccount anon, password voidlinux.\n\n' > "$inc/etc/issue"
cp "$here/start-up.conf" "$inc/etc/dracut.conf.d/10-vergence.conf"
# The start-up screen, for the systems installed from here. The live session has
# no password to ask for, and starts without it (plymouth.enable=0 below).
printf '[Daemon]\nTheme=vergence\nShowDelay=0\n' > "$inc/etc/plymouth/plymouthd.conf"
cp "$here/about.txt" "$inc/etc/skel/Desktop/About This Live Session.txt"
echo 'source /usr/share/vergence/zshrc' > "$inc/etc/skel/.zshrc"
# As vergence-setup does on an installed system.
printf 'ctrl_interface=/run/wpa_supplicant\nupdate_config=1\n' > "$inc/etc/wpa_supplicant/wpa_supplicant.conf"
chmod 600 "$inc/etc/wpa_supplicant/wpa_supplicant.conf"
for f in 50-pipewire.conf 99-pipewire-default.conf; do
    ln -s "/usr/share/alsa/alsa.conf.d/$f" "$inc/etc/alsa/conf.d/$f"
done

# chronyd: the computer's own clock may be far off, and with it no secure site
# or package download works.
services="dbus seatd polkitd rtkit vdm dhcpcd chronyd wpa_supplicant bluetoothd socklog-unix nanoklogd acpid zramen"
name=vergence-$version-live-x86_64
[ -z "$packages" ] || name=vergence-$version-live-UNPUBLISHED-x86_64
if [ -n "$lab" ]; then
    # The live account's password is public: a published image never has sshd.
    services="$services sshd"
    name=vergence-$version-live-LAB-x86_64
    mkdir -m 700 "$inc/etc/skel/.ssh"
    install -m 600 "$lab" "$inc/etc/skel/.ssh/authorized_keys"
fi

# The installer's tools: it fetches nothing. grub brings the old BIOS way.
installer="cryptsetup grub grub-x86_64-efi efibootmgr btrfs-progs dosfstools e2fsprogs plymouth"

# Videos on the graphics chip, in Navigate and elsewhere. The core brings AMD's
# and Nouveau's driver and leaves Intel's to Intel computers; this is for any.
video="intel-media-driver"
# What the computer is, at a glance in Terminal: many people look for it.
extras="fastfetch"
# More room when memory is full: what is used least is kept in it compressed,
# and none of it ever reaches a disk. postsetup.sh says how much.
memory="zramen"

cd "$mk"
# The repository named last is asked first.
./mklive.sh -a x86_64 -r "$VOID" -r "$OURS" ${packages:+-r "$packages"} -c "$work/cache" -H "$work/cache" \
    -p "vergence wpa_supplicant dhcpcd chrony $installer $video $extras $memory" -S "$services" -I "$inc" -x "$here/postsetup.sh" \
    -C "live.shell=/bin/zsh plymouth.enable=0" -T "Vergence $version live, on Void Linux" -o "$work/out/$name.iso"

cd "$work/out"
size=$(stat -c %s "$name.iso")
sha256sum "$name.iso" > "$name.iso.sha256"
echo "build.sh: $work/out/$name.iso, $size bytes"
# GitHub takes no release file of 2 GiB or more.
[ "$size" -lt 2147483648 ] || { echo "build.sh: too large for a GitHub release (2 GiB)" >&2; exit 1; }
