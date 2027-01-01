# The installer's window over a made-up computer (nothing real is asked for: what
# vdm would say is in the same file): a disk chosen, a name, encryption, the
# review; then declined, refused, failed with the disk lost, and done. Pictures
# of each page.
scenario() {
    fixture=$OUT/installer.txt
    cat >"$fixture" <<'EOF'
disk sda,00AB12 512110190592 inside Example SSD 500 | a Windows volume; photos
disk sdb 2000398934016 usb Example Drive
no sdc it is too small: 16 GB are needed
told declined
told the last request was declined; wait 9 s
told step 1 9 Checking the USB stick
told step 5+40 9 Copying the system (1.9 of 4.7 GB), about 2 minutes left
told failed the system could not be copied. What was on the disk is lost, and it does not start.
told step 1 9 Checking the USB stick
told step 9 9 Making it start
told done
EOF
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_INSTALLER_FIXTURE=$fixture $TARGET/vergence-installer" >/dev/null
    wait_for 10 win_up vergence-installer || { check 0 "the window opened"; return; }
    w=$(vctl windows | grep '"vergence-installer"' | head -1 | cut -d' ' -f1)
    has() { vctl tree | grep -qF -- "$1"; }
    node() { vctl tree | grep -F "$1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'; }
    press() { vctl act "$w" "$(node "$1")" press >/dev/null; }
    set_in() { vctl act "$w" "$(node "$1")" set "$2" >/dev/null; }
    to_review() {
        press 'Example SSD 500'; sleep 0.2; press 'button "Continue"'; wait_for 5 has 'Who will use it?'
        press 'button "Continue"'; wait_for 5 has 'Should the disk be encrypted?'
        press 'button "Continue"'; wait_for 5 has 'Ready to install'
    }
    wait_for 5 has 'Where should Vergence go?'
    check "$(yes_if "has 'a Windows volume, photos' && has 'sdc: it is too small'")" "the disks, what is on them, and why one is not offered"
    picture "Install Vergence" disk >/dev/null
    press 'button "Continue"'; sleep 0.5
    check "$(yes_if "has 'Where should Vergence go?'")" "no disk is chosen for a person who has two"
    press 'Example SSD 500'; sleep 0.2; press 'button "Continue"'
    wait_for 5 has 'Who will use it?'
    set_in 'field "Your name"' 'Ada Lovelace'
    check "$(yes_if "wait_for 5 has 'ada-desktop'")" "the account and the computer are named after them"
    set_in 'field "Account name"' root; sleep 0.3
    press 'button "Continue"'; sleep 0.3
    check "$(yes_if "has 'the system' && has 'Who will use it?'")" "a name of the system's own is not taken"
    set_in 'field "Account name"' ada; sleep 0.3
    check "$(yes_if "has 'choice \"Shell\" = \"zsh\"'")" "zsh unless another is chosen"
    vctl act "$w" "$(node 'choice "Shell"')" choose bash >/dev/null
    check "$(yes_if "wait_for 5 has 'choice \"Shell\" = \"bash\"'")" "bash can be"
    picture "Install Vergence" person >/dev/null
    press 'button "Continue"'; wait_for 5 has 'Should the disk be encrypted?'
    press '"Encrypt this disk"'
    check "$(yes_if "wait_for 5 has 'Give me a recovery key too'")" "encryption brings the recovery key"
    picture "Install Vergence" protection >/dev/null
    press 'button "Continue"'; wait_for 5 has 'Ready to install'
    check "$(yes_if "has 'sda, serial number ending in 00AB12' && has 'English (US)'")" "which of two disks alike, and the keyboard layout"
    check "$(yes_if "has 'Ada Lovelace (ada), with bash'")" "the account and its shell"
    check "$(yes_if "has 'Everything on it is lost: a Windows volume, photos' && has 'a password and a recovery key'")" "everything is said once more"
    picture "Install Vergence" review >/dev/null
    press 'button "Install'
    check "$(yes_if "wait_for 5 has 'Nothing was changed.' && has 'Ready to install'")" "declined: back at the review"
    press 'button "Install'
    check "$(yes_if "wait_for 5 has 'wait 9 s' && has 'Ready to install'")" "refused: why is said there"
    press 'button "Install'
    check "$(yes_if "wait_for 5 has 'Step 5 of 9: Copying the system (1.9 of 4.7 GB), about 2 minutes left'")" "how far it is"
    picture "Install Vergence" copying >/dev/null
    check "$(yes_if "wait_for 5 has 'What was on the disk is lost' && has 'did not work'")" "a failure, and what became of the disk"
    picture "Install Vergence" failed >/dev/null
    press 'button "Try Again"'; wait_for 5 has 'Where should Vergence go?'
    to_review
    press 'button "Install'
    check "$(yes_if "wait_for 5 has 'Step 9 of 9: Making it start'")" "the last step"
    picture "Install Vergence" working >/dev/null
    check "$(yes_if "wait_for 5 has 'Vergence is installed' && has 'button \"Restart'")" "done, with Restart"
    picture "Install Vergence" done >/dev/null
    press 'button "Later"'
    i=0; while win_up vergence-installer && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '! win_up vergence-installer')" "Later closes it"
}
