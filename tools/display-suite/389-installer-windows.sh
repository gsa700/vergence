# The installer's window on a made-up computer with Windows on one of two disks:
# how each is started is asked only when Windows stays, with BitLocker said
# beforehand; and erasing what Windows starts from, with Windows on the other
# disk, is warned about.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    has() { vctl tree | grep -qF -- "$1"; }
    node() { vctl tree | grep -F "$1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'; }
    press() { vctl act "$w" "$(node "$1")" press >/dev/null; }
    ticked() { vctl tree | grep -F "Show Windows in Vergence's menu" | grep -q '"on"'; }
    closed() { ! win_up vergence-installer; }
    opens() { # what is pressed first, what of Windows is where, the first page
        printf 'disk sda,00AB12 1000204886016 inside Example SSD 500 | a Windows volume\ndisk sdb,77CD34 1000204886016 inside Example SSD 900\n%b' "$2" > "$OUT/computer.txt"
        vctl spawn "env VERGENCE_INSTALLER_FIXTURE=$OUT/computer.txt $TARGET/vergence-installer" >/dev/null
        wait_for 10 win_up vergence-installer || check 0 "the window opened"
        w=$(vctl windows | grep '"vergence-installer"' | head -1 | cut -d' ' -f1)
        wait_for 5 has "${3:-Where should Vergence go?}"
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
    on 'Windows and Vergence side by side'
    check "$(yes_if "has '4 of 5' && has 'The Windows disk is not written to'")" "Windows stays: a page about starting the two"
    check "$(yes_if "! has 'will ask for its recovery key' && has 'a Windows locked with BitLocker asks'")" "no BitLocker seen: what the menu would mean with it"
    check "$(yes_if "has \"Show Windows in Vergence's menu\" && ! ticked")" "Windows in the menu is not ticked"
    picture "Install Vergence" starting >/dev/null
    on 'Ready to install'
    check "$(yes_if "has 'Starts first' && ! has \"Vergence's menu\"")" "unasked: Windows starts first, and is not in the menu"
    press 'button "Back"'; wait_for 5 has '4 of 5'
    press 'Start Vergence first'; sleep 0.3
    on 'Ready to install'
    check "$(yes_if "has 'Stays, on its own disk'")" "Vergence first, when it is asked for"
    press 'button "Back"'; wait_for 5 has '4 of 5'
    press 'Start Windows first'; press "Show Windows in Vergence's menu"; sleep 0.3
    check "$(yes_if ticked)" "until it is pressed"
    on 'Ready to install'
    check "$(yes_if "has \"Starts first, and is in Vergence's menu\"")" "what was chosen is said again"
    picture "Install Vergence" review >/dev/null
    shut

    opens 'button "Continue"' 'windows sda bitlocker\n' 'First, get your Windows recovery key'
    check "$(yes_if "has 'aka.ms/myrecoverykey' && has 'Suspend protection' && has '1 of 5'")" "BitLocker: its key is spoken of first"
    check "$(yes_if "! has 'Where should Vergence go?'")" "and without the key there is no going on"
    check "$(yes_if "wait_for 12 has 'label \"2. Pause BitLocker'")" "the drawing goes on by itself"
    sleep 1; picture "Install Vergence" key >/dev/null
    press 'I have my recovery key'; sleep 0.3
    on 'Where should Vergence go?'; press 'Example SSD 900'; sleep 0.3
    on 'Who will use it?'; named
    on 'Should the disk be encrypted?'
    on 'Windows and Vergence side by side'
    check "$(yes_if "has 'Windows will ask for its recovery key'")" "BitLocker: what the menu means is said"
    picture "Install Vergence" starting-bitlocker >/dev/null
    on 'Ready to install'
    check "$(yes_if "has 'Starts first' && ! has \"Vergence's menu\"")" "the same with BitLocker"
    shut

    opens 'Example SSD 500' 'windows sda\n'
    check "$(yes_if "has '1 of 4'")" "the disk with Windows itself: nothing to ask"
    shut

    opens 'Example SSD 500' 'windows sda start\nwindows sdb files\n'
    check "$(yes_if "has 'To keep Windows, do not choose this disk'")" "what Windows starts from is on the chosen disk: warned"
    picture "Install Vergence" breaks >/dev/null
    shut

    # The last page says what the computer's own list says, not what was asked.
    ends() { # what its list starts, what is then said, the picture
        opens 'Example SSD 900' "windows sda\nfirst $1\ntold done\n"
        on 'Who will use it?'; named
        on 'Should the disk be encrypted?'
        on 'Windows and Vergence side by side'
        on 'Ready to install'
        press 'button "Install'; wait_for 5 has 'Vergence is installed'
        check "$(yes_if "has '$2'")" "the last page, when its list starts $1"
        picture "Install Vergence" "done-$1" >/dev/null
        shut
    }
    ends windows 'and choose Vergence.'
    ends unnamed 'choose the disk Vergence is on'
    ends vergence 'this computer did not take that'
}
