#!/bin/sh
# The parts of install-test.py that run inside the machines, as root, from a
# text console. "install" in the live session; "window" there, where the
# installer's window was told everything already; "installed" in the new system.
# case.env, beside it, says what is wanted. Answers go to the serial port, a
# line each: "ok ...", "FAIL ...", "note ..." and "END".
exec > /dev/ttyS0 2>&1
here=$(dirname "$0")
. "$here/case.env"
ok() { echo "ok $*"; }
bad() { echo "FAIL $*"; }
engine=$here/vergence-install
[ -x "$engine" ] || engine=/usr/libexec/vergence/vergence-install

# A password's length in four bytes, and the password.
framed() { printf "\\$(printf %03o ${#1})\\000\\000\\000%s" "$1"; }
# As vdm makes one: 48 digits.
key=
[ "$recovery" = no ] || key=$(tr -dc 0-9 < /dev/urandom | head -c 48)
passwords() { framed "$login"; framed "$secret"; framed "$key"; }
plan() { # disk sequence bytes
    printf 'disk=%s\nsequence=%s\nbytes=%s\nencrypt=%s\nrecovery=%s\nuser=ada\nname=Ada Lovelace\nshell=%s\ncomputer=engine\n' \
        "$1" "$2" "$3" "$encrypt" "$recovery" "$shell"
    printf 'zone=America/Chicago\nkeyboard=%s\nnetworks=%s\nwindows-menu=%s\nwindows-first=%s\n' \
        "$keyboard" "$networks" "${windows_menu:-no}" "${windows_first:-no}"
}
seq_of() { cat "/sys/block/$1/diskseq"; }
bytes_of() { echo $(($(cat "/sys/block/$1/size") * 512)); }
refused() { # what is wrong, words of the answer; the plan on standard input
    cat > /tmp/plan
    said=$(passwords | "$engine" run /tmp/plan 2>&1 | tail -1)
    case $said in "failed "*"$2"*"Nothing was changed."*) ok "refused, $1: $said" ;; *) bad "not refused, $1: $said" ;; esac
}

# What has to be true once an install is over.
left_behind() {
    if [ "$recovery" = yes ]; then
        printf %s "$key" | cryptsetup open --test-passphrase --key-file=- "$(blkid -t TYPE=crypto_LUKS -o device | head -1)" \
            && ok "the recovery key opens the disk" || bad "the recovery key does not open it"
    fi
    [ ! -e /dev/mapper/vergence-install ] && ok "nothing stays open" || bad "the encrypted disk stays open"
    grep -qF -e "$login" -e "${secret:-$login}" /run/vergence-install/log && bad "a password is in the log" || ok "no password in the log"
    [ -z "$key" ] || ! grep -qF "$(printf %s "$key" | cut -c1-6)" /run/vergence-install/log || bad "the recovery key is in the log"
}

if [ "$1" = window ]; then
    # Begun in the window, or declined there. The recovery key, as it was read
    # from the screen, is in a file: sudo keeps what it is called with in a log.
    key=$(cat /tmp/key 2> /dev/null)
    state=/run/vergence-install.state
    if [ -n "$declined" ]; then
        # The window read it meanwhile, where there is room for it.
        set -- $(fincore -b -n -o RES,SIZE /run/initramfs/live/LiveOS/squashfs.img)
        [ "$1" = "$2" ] && ok "the stick's system is in memory" || bad "of the stick's system, $1 of $2 bytes are in memory"
        [ ! -e $state ] && ok "nothing was begun" || bad "begun: $(cat $state)"
        pgrep -f "^$engine" > /dev/null && bad "the engine runs" || ok "no engine runs"
        echo; echo END
        exit
    fi
    if [ -n "$anew" ]; then
        before=$(pgrep -o -x vdm)
        grep -q ^step $state && ok "it runs: $(cat $state)" || bad "too late: $(cat $state)"
        sv restart vdm | sed 's/^/note /'
        sleep 2
        grep -q ^step $state && ok "it goes on: $(cat $state)" || bad "it ended too soon: $(cat $state)"
        [ "$(pgrep -o -x vdm)" != "$before" ] && ok "another vdm" || note "vdm is $before still"
        said=$(zsh -c 'zmodload zsh/net/socket; zsocket /run/vdm/power && print -u $REPLY restart && read -t 5 -u $REPLY said; print -r -- $said')
        case $said in "no: Vergence is being installed"*) ok "no restart: $said" ;; *) bad "a restart was not refused: $said" ;; esac
    fi
    n=0
    while grep -q ^step $state && [ $n -lt 600 ]; do sleep 1; n=$((n + 1)); done
    [ "$(cat $state)" = done ] && ok "installed by the window" || bad "the install ended: $(cat $state)"
    left_behind
    grep -rqsF -e "$login" -e "${secret:-$login}" ${key:+-e "$key" -e "$(printf %s "$key" | sed 's/....../&-/')"} /var/log /run/vergence-install* /home/anon/.cache /home/anon/.local/state \
        && bad "a password or the key is in a log" || ok "no password in any log"
    ls -la /run/vergence-install* | sed 's/^/note /'
    sed 's/^/log /' /run/vergence-install/log
    echo; echo END
    exit
fi

if [ "$1" = install ]; then
    "$engine" disks | sed 's/^/note /'
    stick=$(lsblk -rno PKNAME,MOUNTPOINT | sed -n 's| /run/initramfs/live$||p')
    stick=${stick:-$(findmnt -rno SOURCE /run/initramfs/live | sed 's|/dev/||')}
    plan "$target" $(($(seq_of "$target") + 1000)) "$(bytes_of "$target")" | refused "another number" "another disk"
    plan "$target" "$(seq_of "$target")" 1000 | refused "another size" "another disk"
    plan "$stick" "$(seq_of "$stick")" "$(bytes_of "$stick")" | refused "the stick" "running from it"
    if [ -z "$damaged" ]; then
        plan "$target" "$(seq_of "$target")" "$(bytes_of "$target")" | sed 's/^user=.*/user=dbus/' | refused "a name the system has" "the system's own"
        [ "$(head -c 1048576 "/dev/$target" | tr -d '\0' | wc -c)" = 0 ] && ok "and nothing was written" || bad "the disk was written to"
    fi
    [ -z "$small" ] || plan "$small" "$(seq_of "$small")" "$(bytes_of "$small")" | refused "too small" "too small"
    if [ -n "$other" ]; then
        if [ -n "$windows" ]; then
            # Divided as Windows does it, with a program of ours in its place.
            p=$other; case $p in *[0-9]) p=${p}p ;; esac
            printf 'label: gpt\nsize=100M,type=%s\nsize=16M,type=%s\nsize=1G,type=%s\n' \
                C12A7328-F81F-11D2-BA4B-00A0C93EC93B E3C9E316-0B5C-4DB8-817D-F92DF00215AE \
                EBD0A0A2-B9E5-4433-87C0-68B6B72699C7 | sfdisk -q "/dev/$other"
            udevadm settle
            mkfs.vfat -F 32 -i 5A8060FA "/dev/${p}1" > /dev/null
            # Its own volume, as far as blkid looks: a boot sector and the records it points at.
            # In one write: after each, udev looks at it anew.
            truncate -s 36864 /tmp/volume
            at() { printf "$2" | dd of=/tmp/volume bs=1 seek="$1" conv=notrunc status=none; }
            at 3 'NTFS    '; at 11 '\000\002\010'; at 21 '\370'; at 40 '\377\377\037'; at 48 '\004'; at 56 '\010'
            at 64 '\366'; at 68 '\001'; at 72 '\001\002\003\004\005\006\007\010'; at 510 '\125\252'
            at 16384 FILE; at 19456 FILE; at 32768 FILE
            dd if=/tmp/volume of="/dev/${p}3" bs=36864 conv=fsync status=none
            # What udev says of it is what the installer reads.
            for _ in 1 2 3 4 5; do
                udevadm settle
                udevadm info -q property "/dev/${p}3" | grep -qx ID_FS_TYPE=ntfs && break
                echo "note udev does not have the volume yet"
                sleep 1; udevadm trigger --settle "/dev/${p}3"
            done
            udevadm info -q property "/dev/${p}3" | grep -qx ID_FS_TYPE=ntfs || bad "no volume of Windows' kind"
            printf 'serial --unit=0 --speed=115200\nterminal_output serial\necho\necho "ok Windows starts"\necho END\nsleep 60\n' > /tmp/theirs.cfg
            mkdir -p /tmp/m && mount "/dev/${p}1" /tmp/m && mkdir -p /tmp/m/EFI/Microsoft/Boot
            grub-mkstandalone -O x86_64-efi -o /tmp/m/EFI/Microsoft/Boot/bootmgfw.efi boot/grub/grub.cfg=/tmp/theirs.cfg \
                || bad "no program in the place of Windows'"
            umount /tmp/m
            efibootmgr -q -c -d "/dev/$other" -p 1 -L "Windows Boot Manager" -l '\EFI\Microsoft\Boot\bootmgfw.efi'
            udevadm settle
            "$engine" disks | grep '^Windows starts from .*5A80-60FA, and is in' | sed 's/^/ok /' | grep . || bad "no Windows is found"
            # The disk as a whole, which is what the next lines use.
            set -- "$1" "/dev/${p}1"
        else
            set -- "$1" "/dev/$other"
            mkfs.ext4 -qF "$2"
        fi
        # The disk beside is in use: something on it is mounted.
        mkdir -p /tmp/m && mount "$2" /tmp/m && echo kept > /tmp/m/kept
        plan "$other" "$(seq_of "$other")" "$(bytes_of "$other")" | refused "in use" "in use"
        umount /tmp/m
        before=$(sha256sum < "/dev/$other")
    fi
    if [ -n "$old" ]; then
        # Something was on it: a volume group, and a file system at a place of its own.
        printf 'label: gpt\nsize=3G\nsize=2G\n' | sfdisk -q "/dev/$target"
        udevadm settle
        p=$target; case $p in *[0-9]) p=${p}p ;; esac
        mkfs.btrfs -q -f "/dev/${p}1"; mkfs.ext4 -qF "/dev/${p}2"
        udevadm settle
        "$engine" disks | sed 's/^/note /'
    fi
    if [ -n "$damaged" ]; then
        plan "$target" "$(seq_of "$target")" "$(bytes_of "$target")" | refused "a damaged stick" "is damaged"
        [ "$(head -c 1048576 "/dev/$target" | tr -d '\0' | wc -c)" = 0 ] && ok "the disk is as it was" || bad "the disk was written to"
        echo; echo END
        exit
    fi
    if [ -n "$stopped" ]; then
        # Killed in the middle of the copying: then it does not start, says what it is, and can be tried again.
        plan "$target" "$(seq_of "$target")" "$(bytes_of "$target")" > /tmp/plan
        passwords > /tmp/two
        "$engine" run /tmp/plan < /tmp/two > /tmp/said 2>&1 &
        run=$!
        n=0; while ! grep -q '^step 5' /tmp/said && [ $n -lt 120 ]; do sleep 1; n=$((n + 1)); done
        sleep 4
        kill -9 $run
        rm /tmp/two
        sleep 2
        pgrep -x cp > /dev/null && bad "a copy goes on" || ok "nothing goes on after it was killed"
        "$engine" disks | grep "^$target .*not finished" > /dev/null && ok "it can be chosen again" \
            || bad "it cannot be chosen again: $("$engine" disks | grep "^$target ")"
        lsblk -rno PARTLABEL "/dev/$target" | grep -q 'not' && ok "the disk says it is not finished" || bad "the disk looks finished"
        [ "$(head -c 440 "/dev/$target" | tr -d '\0' | wc -c)" = 0 ] && ok "it has no boot loader" || bad "it has a boot loader"
    fi
    umount_before=$(wc -l < /proc/self/mountinfo)
    plan "$target" "$(seq_of "$target")" "$(bytes_of "$target")" > /tmp/plan
    start=$(date +%s)
    passwords | "$engine" run /tmp/plan > /tmp/said 2>&1
    code=$?
    sed 's/^/note /' /tmp/said
    [ $code = 0 ] && ok "installed in $(($(date +%s) - start)) s" || bad "the install ended with $code"
    [ "$(wc -l < /proc/self/mountinfo)" = "$umount_before" ] && ok "nothing stays mounted" || bad "something stays mounted"
    left_behind
    # For the test alone, which types it at a start of the disk.
    [ -z "$key" ] || echo "key $key"
    [ -z "$other" ] || { [ "$(sha256sum < "/dev/$other")" = "$before" ] && ok "the disk beside it is untouched" || bad "the disk beside it was changed"; }
    if [ -n "$windows" ]; then
        efibootmgr | cut -c1-70 | sed 's/^/note /'
        n() { efibootmgr | sed -n "s/^Boot\(....\)\* $1.*/\1/p" | head -1; }
        case $(efibootmgr | sed -n 's/^BootOrder: //p') in
            "$(n 'Windows Boot Manager'),$(n Vergence)"*) ok "Windows first, then Vergence" ;;
            *) bad "the computer's list is not in the order asked for" ;;
        esac
        "$engine" disks | grep -qx "the computer starts Windows by itself" && ok "which the installer reads back" || bad "the installer reads another order"
    fi
    lsblk -o NAME,SIZE,FSTYPE,LABEL,PARTLABEL | sed 's/^/note /'
    sed 's/^/log /' /run/vergence-install/log
    echo; echo END
    exit
fi

# ---- the new system ----
is() { [ "$2" = "$3" ] && ok "$1: $2" || bad "$1: $2, not $3"; }
is "computer" "$(cat /proc/sys/kernel/hostname)" "$computer"
is "zone" "$(readlink /etc/localtime)" /usr/share/zoneinfo/America/Chicago
if [ -n "$windows" ]; then
    # Started without a network, so that only the computer's clock was asked.
    off=$(($(date +%s) - now))
    [ $off -gt -60 ] && [ $off -lt 900 ] && ok "the time is right from a clock in local time" || bad "the time is $off s off"
    grep -q "chainloader /EFI/Microsoft/Boot/bootmgfw.efi" /boot/grub/grub.cfg && ok "Windows is in the menu" || bad "no Windows in the menu"
fi
is "root is on" "$(findmnt -rno FSTYPE /)" btrfs
for m in / /home /var/log /var/cache /.snapshots /boot /boot/efi; do
    findmnt -rno TARGET "$m" > /dev/null && ok "mounted: $m" || bad "not mounted: $m"
done
[ "$encrypt" = no ] || { lsblk -rno TYPE "$(findmnt -rno SOURCE / | sed 's/\[.*//')" | grep -q crypt && ok "encrypted" || bad "not encrypted"; }
if [ "$encrypt" = yes ]; then
    grep -q ' splash ' /proc/cmdline && ok "with the start-up screen" || bad "no start-up screen: $(cat /proc/cmdline)"
    [ -s /usr/share/plymouth/themes/vergence/yours.png ] && ok "which names the keyboard layout" || bad "the keyboard layout has no name there"
else
    grep -q 'plymouth.enable=0' /proc/cmdline && ok "without the start-up screen" || bad "a start-up screen with nothing to ask"
fi
pgrep plymouthd > /dev/null && bad "the start-up screen holds the display still" || ok "the start-up screen is over"
said=$(getent passwd ada | cut -d: -f7)
[ "$said" = "/bin/$shell" ] && ok "their shell: $said" || bad "their shell: $said, not $shell"
# As a terminal starts it: Vergence's setup is loaded, and its prompt is shown.
said=$(su -s "/bin/$shell" ada -c "HOME=/home/ada $shell -ic 'typeset -f' 2>/dev/null" | grep -c _vg_load)
[ "$said" -gt 0 ] && ok "with Vergence's setup" || bad "without Vergence's setup"
id ada | grep -q wheel && ok "an administrator" || bad "not an administrator: $(id ada)"
id anon > /dev/null 2>&1 && bad "the live account is there" || ok "no live account"
is "root's password" "$(sed -n 's/^root:\([^:]*\):.*/\1/p' /etc/shadow)" "!"
sudo -k -u ada sudo -n true 2> /dev/null && bad "sudo asks for no password" || ok "sudo asks"
[ "$(stat -c '%U %a' /home/ada)" = "ada 700" ] && ok "the home is theirs alone" || bad "home: $(stat -c '%U %a' /home/ada)"
find /home/ada ! -user ada | grep -q . && bad "something in the home is not theirs"
# Half the memory, 8 GB at most, compressed (postsetup.sh); nothing on a disk.
want=$(awk '/^MemTotal/ { m = int($2 / 2048); print (m > 8192 ? 8192 : m) }' /proc/meminfo)
said=$(swapon --show=NAME,SIZE --bytes --noheadings | awk '{ print $1, int($2 / 1048576 + 0.5) }')
near=$(echo "$said" | awk -v want="$want" 'NR > 1 || $1 !~ /^\/dev\/zram/ || $2 < want - 2 || $2 > want + 2 { bad = 1 } END { print bad ? "no" : "yes" }')
[ "$near" = yes ] && grep -q '\[zstd\]' /sys/block/zram0/comp_algorithm && [ "$(cat /proc/sys/vm/swappiness)" = 100 ] \
    && ok "compressed memory: $said MB" || bad "compressed memory: ${said:-none}, $want MB expected"
down=$(sv status /var/service/* | grep -v '^run:' | cut -c1-80)
[ -z "$down" ] && ok "every service runs" || bad "services: $down"
[ -e /var/service/sshd ] && bad "an ssh server is on" || ok "no ssh server"
# Ready for an adapter plugged in later, and nothing said of the wired ports.
# An interface with such a name is no Wi-Fi card, but is taken for one.
pgrep -x bluetoothd > /dev/null && ok "bluetoothd waits for a radio" || bad "bluetoothd does not run"
cat /var/log/socklog/*/current > /tmp/before
grep -qE "nl80211: .*ifname=(lo|e)" /tmp/before && bad "wpa_supplicant takes the wired ports" || ok "wpa_supplicant leaves the wired ports alone"
ip link add wlx9 type dummy && sleep 3
cat /var/log/socklog/*/current | grep -q "wlx9: " && ok "wpa_supplicant takes a card that comes later" || bad "wpa_supplicant does not see a card that comes later"
ip link del wlx9
[ -s /var/lib/dbus/machine-id ] && ok "machine number $(cat /var/lib/dbus/machine-id)" || bad "no machine number"
grep -q anon /etc/issue && bad "the live session's greeting"
grep -qx clientid /etc/dhcpcd.conf && ! grep -q '^duid' /etc/dhcpcd.conf && ok "known to a DHCP server by its network card" || bad "another computer to a DHCP server at each install"
for f in /var/lib/vdm/autologin /etc/vergence/desktop.toml /etc/vergence/live-image /etc/sudoers.d/99-void-live; do
    [ -e "$f" ] && bad "left of the live session: $f"
done
"$engine" run /dev/null < /dev/null | grep -q 'not a live session' && ok "the installer refuses here" || bad "the installer runs here"
xbps-pkgdb -a > /tmp/pkgdb 2>&1
[ -s /tmp/pkgdb ] && sed 's/^/note pkgdb /' /tmp/pkgdb | head -20 || ok "every package is whole"
grep menuentry /boot/grub/grub.cfg | cut -c1-90 | sed 's/^/note /'
df -h / /boot /boot/efi | sed 's/^/note /'
if [ "$2" = again ]; then
    # As a new kernel does: the next start is with this one.
    xbps-reconfigure -f "$(xbps-query -p pkgver "linux$(uname -r | cut -d. -f1,2)" | sed 's/-[^-]*$//')" > /tmp/made 2>&1 \
        && ok "the start-up image was made again" || bad "making it: $(tail -2 /tmp/made)"
    sync
fi
echo; echo END
