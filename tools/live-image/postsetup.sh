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

# What the live session stands on: better no image than one without these.
for f in usr/bin/vdm usr/share/vergence/zshrc bin/zsh usr/share/alsa/alsa.conf.d/50-pipewire.conf; do
    [ -e "$root/$f" ] || { echo "postsetup: the image has no /$f" >&2; exit 1; }
done
grep -q '^_seatd:' "$root/etc/group"
