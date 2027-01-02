#!/bin/sh
# The part of test.py that runs inside the live session, as root, from a text
# console. Its answers go to the serial port, a line each: "ok ..." or
# "FAIL ...", "PICTURE name" where test.py is to look at the screen, and "END".
exec > /dev/ttyS0 2>&1
who=anon
home=/home/$who
log=$home/.local/state/vergence/server.log
ok() { echo "ok $*"; }
bad() { echo "FAIL $*"; }
picture() { echo "PICTURE $1"; sleep 5; }

echo "version $(cat /usr/share/vergence/version)"

grep -rqs "automatic login for $who on VT" /var/log/socklog && ok "logged in by itself" || bad "no automatic login"
boot=$(sed -n 's/^btime //p' /proc/stat)
line=$(sed 's/\x1b\[[0-9;]*m//g' "$log" | grep '"vergence-desktop" window .* shown at' | head -1)
[ -n "$line" ] && ok "desktop shown $(( $(date -d "$(echo "$line" | cut -c1-19)Z" +%s) - boot )) s after the kernel started" || bad "the desktop was never shown"

grep -q '"vergence-welcome" window .* shown at' "$log" && ok "Welcome opened by itself" || bad "Welcome did not open"
# test.py chose it there, with the keyboard.
zone=$(readlink /etc/localtime)
case $zone in */Asia/Tokyo) ok "the time zone chosen in Welcome is the computer's" ;; *) bad "the time zone chosen in Welcome: ${zone:-none}" ;; esac

# Half the memory, 8 GB at most, compressed (postsetup.sh); nothing on a disk.
want=$(awk '/^MemTotal/ { m = int($2 / 2048); print (m > 8192 ? 8192 : m) }' /proc/meminfo)
said=$(swapon --show=NAME,SIZE --bytes --noheadings | awk '{ print $1, int($2 / 1048576 + 0.5) }')
near=$(echo "$said" | awk -v want="$want" 'NR > 1 || $1 !~ /^\/dev\/zram/ || $2 < want - 2 || $2 > want + 2 { bad = 1 } END { print bad ? "no" : "yes" }')
[ "$near" = yes ] && grep -q '\[zstd\]' /sys/block/zram0/comp_algorithm && [ "$(cat /proc/sys/vm/swappiness)" = 100 ] \
    && ok "compressed memory: $said MB" || bad "compressed memory: ${said:-none}, $want MB expected"
down=$(sv status /var/service/* | grep -v '^run:' | cut -c1-80)
[ -z "$down" ] && ok "every service runs" || bad "services: $down"
chronyc -n waitsync 30 0 0 1 > /dev/null 2>&1 && ok "the clock is set from the network" || bad "the clock is not set from the network"
# The live account's password is public.
if [ -e /var/service/sshd ]; then
    [ -e $home/.ssh/authorized_keys ] && ok "an ssh server: a lab image" || bad "an ssh server is on"
else
    ok "no ssh server"
fi
ls /var/db/xbps/keys/20:9f:56:80:a5:63:e3:f1:dd:71:07:76:fb:a9:f2:02.plist > /dev/null 2>&1 \
    && grep -q '^repository=https://' /etc/xbps.d/20-vergence.conf && ok "updates from the signed repository" || bad "the package repository is not set up"
ls /var/db/xbps/keys/fc:7d:e0:e2:14:09:b2:6c:83:2e:e2:5e:53:d3:87:18.plist > /dev/null 2>&1 \
    && ok "the repository's spare key is trusted" || bad "the repository's spare key is missing"
sudo -k -u $who sudo -n true 2> /dev/null && bad "sudo asks for no password" || ok "sudo asks for a password"
[ -s /var/lib/dbus/machine-id ] && ok "a machine number of its own" || bad "D-Bus made no machine number"
grep -q '^after = 0' /etc/vergence/desktop.toml && ok "does not lock by itself" || bad "may lock by itself"
[ -s "$home/Desktop/About This Live Session.txt" ] && ok "the note is on the desktop" || bad "no note on the desktop"

[ -e /usr/share/icons/hicolor/index.theme ] && ok "the icon folders' list is there" || bad "no hicolor/index.theme: icons show as letters"
for f in /usr/share/applications/vergence-*.desktop; do
    i=$(sed -n 's/^Icon=//p' "$f" | head -1)
    ls /usr/share/icons/Vergence/scalable/apps/"$i".svg /usr/share/icons/hicolor/scalable/apps/"$i".svg 2> /dev/null | grep -q . \
        || bad "no icon for $(basename "$f" .desktop)"
done

# Back to the session, drawn again from nothing.
vt=$(tr '\0' '\n' < "/proc/$(pgrep -o -x vergence-files)/environ" | sed -n 's/^XDG_VTNR=//p')
chvt "${vt:-8}"
sleep 5
picture again
# The Dock's clock has to move: a picture that stands still is a dead one.
sleep 65
picture later

tr '\0' '\n' < "/proc/$(pgrep -o -x vergence-files)/environ" | grep -E '^(DBUS|XDG|VERGENCE|WAYLAND|HOME|PATH|LANG|USER|SHELL)[A-Z_]*=' \
    | sed "s/'/'\\\\''/g; s/=\(.*\)/='\1'/; s/^/export /" > /tmp/session-env
shown() { grep 'window .* shown at' "$log" | grep -vc vergence-desktop; }
for f in /usr/share/applications/vergence-*.desktop; do
    app=$(basename "$f" .desktop)
    case $app in vergence-quit | vergence-screenshot) continue ;; esac
    run=$(sed -n 's/^Exec=//p' "$f" | head -1 | sed 's/ %.*//')
    before=$(shown)
    su -s /bin/sh "$who" -c ". /tmp/session-env; exec setsid $run > /tmp/$app.log 2>&1 < /dev/null" &
    n=0
    while [ "$(shown)" -le "$before" ] && [ $n -lt 60 ]; do sleep 0.5; n=$((n + 1)); done
    [ "$(shown)" -gt "$before" ] && ok "$app opens" || bad "$app: no window in 30 s: $(tail -1 /tmp/$app.log | cut -c1-120)"
done
sleep 3
picture apps
crashed=$(dmesg | grep -E 'segfault|Out of memory' | head -3)
[ -z "$crashed" ] && ok "nothing crashed" || bad "crashed: $crashed"
grep -q panicked "$log" && bad "the server's log has a panic"
echo END
