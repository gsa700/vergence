# Settings > Privacy > Remote: SSH on and off, whether passwords are taken, and
# the keys let in to the account. What vdm would answer is a file's
# (VERGENCE_SSH_TRIED): nothing of this computer's is asked or changed, and the
# keys are the throwaway home's. vdm's own side is tools/live-image's to try.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    [ -n "$home" ] && [ "$home" != "$(getent passwd "$(id -u)" | cut -d: -f6)" ] || { check 0 "a throwaway home"; return; }
    rm -rf "$home/.ssh"
    tried=$OUT/tried; echo off > "$tried"
    ssh-keygen -q -t ed25519 -N '' -C ada@laptop -f "$OUT/one"
    ssh-keygen -q -t ed25519 -N '' -C bob@tablet -f "$OUT/two"
    w_of() { vctl windows | grep '"vergence-settings"' | head -1 | cut -d" " -f1; }
    node() { vctl find "* > $1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'; }
    does() { vctl act "$(w_of)" "$(node "$1")" "$2" >/dev/null; }
    has() { i=0; while ! vctl tree | grep -qF "$1" && [ $i -lt 60 ]; do sleep 0.1; i=$((i + 1)); done; vctl tree | grep -qF "$1"; }
    is_off() { vctl tree | grep -F "switch \"$1\"" | grep -qF "[off]"; }
    vctl spawn "env HOME=$home VERGENCE_SSH_TRIED=$tried $TARGET/vergence-settings --page remote" >/dev/null
    check "$(yes_if "has 'Off: no other computer can connect.'")" "SSH is off, and it is said"
    check "$(yes_if "has 'On, but SSH is off'")" "Remote is on: it says that it needs SSH"
    check "$(yes_if "has 'No key yet'")" "no key yet"
    vctl tree > "$OUT/off.txt"; shot MEM-1 off >/dev/null
    does "switch:Allow SSH connections" press
    check "$(yes_if "has 'On, but no key is let in to your account yet'")" "turned on: it says what is missing"
    check "$(yes_if "has 'On: you can reach this computer from another'")" "Remote no longer asks for SSH"
    check "$(yes_if "grep -qx 'on keys' '$tried'")" "with keys only"
    vctl tree > "$OUT/on.txt"; shot MEM-1 on >/dev/null
    put() { vctl act "$(w_of)" "$(node 'text field:Public key')" set "$1" >/dev/null; sleep 0.3; }
    put hello
    does "button:Add the key" press
    check "$(yes_if "has 'Not done: it is not an SSH public key'")" "what is no key is not taken"
    check "$(yes_if "[ ! -e '$home/.ssh/authorized_keys' ]")" "and nothing is written"
    put "$(cat "$OUT/one.pub")"
    does "button:Add the key" press
    check "$(yes_if "has 'ada@laptop'")" "a pasted key is listed"
    check "$(yes_if "has '$(ssh-keygen -lf "$OUT/one.pub" | cut -d' ' -f2)'")" "with the fingerprint ssh-keygen gives"
    check "$(yes_if "cmp -s '$OUT/one.pub' '$home/.ssh/authorized_keys'")" "and is in the file as it was pasted"
    check "$(yes_if "[ \"$(stat -c '%a' "$home/.ssh" "$home/.ssh/authorized_keys" | tr '\n' ' ')\" = '700 600 ' ]")" "which is its owner's alone"
    cat "$OUT/two.pub" >> "$home/.ssh/authorized_keys"
    does "switch:Also allow passwords" press
    check "$(yes_if "has 'so can anyone who knows an account'")" "passwords allowed: it says what that means"
    check "$(yes_if "has 'bob@tablet'")" "a key written by another program is seen"
    shot MEM-1 keys >/dev/null
    does "button:Remove ada@laptop" press; sleep 0.5
    check "$(yes_if "cmp -s '$OUT/two.pub' '$home/.ssh/authorized_keys'")" "removed: the other key stays"
    does "button:Add a key from a file" press; sleep 1
    check "$(yes_if "vctl windows | grep -q 'Add a key'")" "a key from a file: the file dialog"
    vctl key Escape >/dev/null; sleep 0.3
    does "switch:Allow SSH connections" press
    check "$(yes_if "has 'Off: no other computer can connect.'")" "turned off again"
    vctl tree > "$OUT/last.txt"
    rm -rf "$home/.ssh"
}
