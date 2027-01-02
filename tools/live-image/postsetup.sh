#!/bin/sh
# Run by void-mklive on the image's root folder ($1), its packages installed.
set -eu
root=$1
[ -n "$root" ] && [ -d "$root/etc" ] || exit 1

# The power key is the running session's (the same line vergence-setup adds).
handler=$root/etc/acpi/handler.sh
grep -q 'logger "PowerButton pressed' "$handler"
sed -i '/logger "PowerButton pressed/i\                [ -e /run/vdm/power-key ] \&\& { logger "PowerButton: the Vergence session asks"; exit 0; }' "$handler"
grep -q 'vdm/power-key' "$handler"

# The Welcome window opens with the live session (the account is made from skel).
mkdir -p "$root/etc/skel/.config/autostart"
cp "$root/usr/share/applications/vergence-welcome.desktop" "$root/etc/skel/.config/autostart/"
# The installer on its desktop: FileView starts an entry there only where it is
# marked as a program. An install leaves it out (crates/vergence-install/src/check.rs).
install -m 755 "$root/usr/share/applications/vergence-installer.desktop" "$root/etc/skel/Desktop/Install Vergence.desktop"

# Made when D-Bus was set up, here: every computer started from the image, and
# every one installed from it, would have the same number. D-Bus makes one.
rm -f "$root/var/lib/dbus/machine-id" "$root/etc/machine-id"

# Keeping the right time, the live session leaves the computer's own clock as it
# is: a Windows there has it in local time, and this system would write UTC. An
# installed system sets it (crates/vergence-install/src/check.rs leaves these out).
if [ -e "$root/etc/sv/chronyd/conf" ] || ! grep -q '^rtcsync' "$root/etc/chrony.conf" || ! grep -q OPTS "$root/etc/sv/chronyd/run"; then
    echo "postsetup: chrony is not as expected" >&2
    exit 1
fi
grep -v '^rtcsync' "$root/etc/chrony.conf" > "$root/etc/vergence/live-chrony.conf"
echo 'OPTS="-f /etc/vergence/live-chrony.conf"' > "$root/etc/sv/chronyd/conf"

# Compressed memory for what is used least, in place of a swap partition: up to
# half the memory, 8 GB at most, and none of it taken before it is needed. It is
# far faster than a disk, so the kernel uses it sooner, and a page at a time.
if ! grep -q ZRAM_MAX_SIZE "$root/etc/sv/zramen/conf" || ! grep -q '\./conf' "$root/etc/sv/zramen/run"; then
    echo "postsetup: zramen is not as expected" >&2
    exit 1
fi
cat > "$root/etc/sv/zramen/conf" <<'EOF'
export ZRAM_COMP_ALGORITHM=zstd
export ZRAM_SIZE=50
export ZRAM_MAX_SIZE=8192
EOF
mkdir -p "$root/etc/sysctl.d"
printf 'vm.swappiness=100\nvm.page-cluster=0\n' > "$root/etc/sysctl.d/60-compressed-memory.conf"

# What the kernel leaves open for old networks, and nothing here needs: another
# computer changing where traffic goes, and answers by a way they cannot come
# (loosely: with two networks at once they may). And in /tmp, nobody is led to
# write into a file or a pipe somebody else put there.
cat > "$root/etc/sysctl.d/50-vergence.conf" <<'EOF'
net.ipv4.conf.all.accept_redirects=0
net.ipv4.conf.default.accept_redirects=0
net.ipv6.conf.all.accept_redirects=0
net.ipv6.conf.default.accept_redirects=0
net.ipv4.conf.all.send_redirects=0
net.ipv4.conf.default.send_redirects=0
net.ipv4.conf.default.accept_source_route=0
net.ipv4.conf.all.rp_filter=2
net.ipv4.conf.default.rp_filter=2
fs.protected_fifos=2
fs.protected_regular=2
net.core.bpf_jit_harden=2
EOF
# Protocols hardly anyone uses, which any program could have loaded, with a
# history of faults that gave it the whole computer.
mkdir -p "$root/etc/modprobe.d"
for m in dccp sctp rds tipc rxrpc; do
    echo "install $m /bin/false"
done > "$root/etc/modprobe.d/50-vergence.conf"

# Wi-Fi's service runs on every computer, with a card or not, so that one plugged
# in later works at once. Void's takes the wired interfaces too, which it can do
# nothing with but say so at each start: kept to the names Wi-Fi cards have.
if [ -e "$root/etc/sv/wpa_supplicant/conf" ] || ! grep -q WPA_INTERFACE "$root/etc/sv/wpa_supplicant/run"; then
    echo "postsetup: wpa_supplicant is not as expected" >&2
    exit 1
fi
echo "WPA_INTERFACE='wl*'" > "$root/etc/sv/wpa_supplicant/conf"

# To a DHCP server a computer is the same one by its network card. Void's setting
# names it by a number made anew at each install: a computer installed again was
# another one, and its reserved address was still taken by the one it had been.
dhcp=$root/etc/dhcpcd.conf
sed -i 's/^duid$/clientid/' "$dhcp"
if grep -q '^duid' "$dhcp" || [ "$(grep -c '^clientid$' "$dhcp")" != 1 ]; then
    echo "postsetup: dhcpcd.conf is not as expected" >&2
    exit 1
fi

# The start-up image an installed system uses, made now, the slow part of an
# install: with etc/dracut.conf.d/10-vergence.conf it fits any computer.
for k in "$root"/boot/vmlinuz-*; do
    k=${k##*/vmlinuz-}
    chroot "$root" dracut --force --kver "$k" "/boot/initramfs-$k.img"
    chroot "$root" lsinitrd "/boot/initramfs-$k.img" > "$root/tmp/in-it"
    for f in bin/cryptsetup bin/btrfs keymaps/i386/qwertz/de-latin1.map bin/plymouthd plymouth/script.so themes/vergence/vergence.script; do
        grep -q "$f" "$root/tmp/in-it" || { echo "postsetup: the start-up image has no $f" >&2; exit 1; }
    done
    rm "$root/tmp/in-it"
done
echo 'start-up=ready' >> "$root/etc/vergence/live-image"

# Vergence's setup for bash too, for an account that chooses it: at the end of
# the system's own file, whose prompt would win otherwise.
echo 'source /usr/share/vergence/bashrc' >> "$root/etc/skel/.bashrc"

# What the live session stands on: better no image than one without these.
for f in usr/bin/vdm usr/bin/vergence-installer usr/libexec/vergence/vergence-install usr/share/vergence/zshrc usr/share/vergence/bashrc bin/bash etc/runit/core-services/95-vergence-start-up.sh bin/zsh bin/fastfetch usr/share/alsa/alsa.conf.d/50-pipewire.conf \
    bin/cryptsetup bin/grub-install bin/efibootmgr bin/mkfs.btrfs bin/mkfs.vfat bin/mkfs.ext4 bin/sfdisk \
    usr/lib/grub/i386-pc usr/lib/grub/x86_64-efi usr/lib/dri/iHD_drv_video.so usr/lib/dri/radeonsi_drv_video.so; do
    [ -e "$root/$f" ] || { echo "postsetup: the image has no /$f" >&2; exit 1; }
done
grep -q '^_seatd:' "$root/etc/group"
