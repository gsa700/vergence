# The installer's window on a made-up computer with Windows on one of two disks:
# how each is started is asked only when Windows stays, with BitLocker said
# beforehand; and erasing what Windows starts from, with Windows on the other
# disk, is warned about.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    has() { vctl tree | grep -qF -- "$1"; }
    node() { vctl tree | grep -F "$1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'; }
    press() { vctl act "$w" "$(node "$1")" press >/dev/null; }
    closed() { ! win_up vergence-installer; }
    opens() { # the page, what of Windows is where
        printf 'disk sda,00AB12 1000204886016 inside Example SSD 500 | a Windows volume\ndisk sdb,77CD34 1000204886016 inside Example SSD 900\n%b' "$2" > "$OUT/computer.txt"
        vctl spawn "env VERGENCE_INSTALLER_FIXTURE=$OUT/computer.txt $TARGET/vergence-installer" >/dev/null
        wait_for 10 win_up vergence-installer || check 0 "the window opened"
        w=$(vctl windows | grep '"vergence-installer"' | head -1 | cut -d' ' -f1)
        wait_for 5 has 'Where should Vergence go?'
        press "$1"; sleep 0.3
    }
    on() { press 'button "Continue"'; wait_for 5 has "$1"; }
    named() { vctl act "$w" "$(node 'field "Your name"')" set 'Ada Lovelace' >/dev/null; sleep 0.3; }
    shut() {
        kill "$(vctl windows | grep '"vergence-installer"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')"
        wait_for 5 closed
    }

    opens 'Example SSD 900' 'windows sda\n'
    on 'Who will use it?'; named
    on 'Should the disk be encrypted?'
    on 'Starting Windows and Vergence'
    check "$(yes_if "has '4 of 5' && has 'That disk is not written to'")" "Windows stays: a page about starting the two"
    check "$(yes_if "! has 'BitLocker'")" "no word of BitLocker where there is none"
    picture "Install Vergence" starting >/dev/null
    press 'Start Windows first'; sleep 0.3
    on 'Ready to install'
    check "$(yes_if "has \"Starts first, and is in Vergence's menu\"")" "what was chosen is said again"
    picture "Install Vergence" review >/dev/null
    shut

    opens 'Example SSD 900' 'windows sda bitlocker\n'
    on 'Who will use it?'; named
    on 'Should the disk be encrypted?'
    on 'Starting Windows and Vergence'
    check "$(yes_if "has 'recovery key. Have that key at hand before you go on'")" "BitLocker: its key is spoken of first"
    picture "Install Vergence" bitlocker >/dev/null
    on 'Ready to install'
    check "$(yes_if "has 'Stays, on its own disk' && ! has \"Vergence's menu\"")" "and Windows is not in the menu unasked"
    shut

    opens 'Example SSD 500' 'windows sda\n'
    check "$(yes_if "has '1 of 4'")" "the disk with Windows itself: nothing to ask"
    shut

    opens 'Example SSD 500' 'windows sda start\nwindows sdb files\n'
    check "$(yes_if "has 'Windows will not start any more once this disk is erased'")" "what Windows starts from is on the chosen disk: warned"
    picture "Install Vergence" breaks >/dev/null
    shut
}
