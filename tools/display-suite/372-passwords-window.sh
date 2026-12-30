# The Passwords window over a stand-in for its service (invented entries, a yes to
# every question): the list, an entry shown for a while and then not, a copy
# that is marked a secret, one added, changed and removed, what was typed asked
# about, and what the window says when the store is not open. What it shows of a
# secret is in no tree. Another program's file is looked at, brought in and deleted, and all of them written to one. Pictures: import, import-left, imported, export-ask, exported, main, shown, add, edit, remove, closed, first,
# other, machine, damaged, back. Then once as it is installed: private, with nothing of it to be seen.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    s=$HEADLESS/keys; rm -f "$s"*
    has() { app_tree vergence-passwords | grep -qF -- "$1"; }
    lacks() { ! has "$1"; }
    asked() { grep -qF -- "$1" "$s.asked"; }
    win() { vctl windows | grep "native \"${1:-Passwords}\" \"vergence-passwords\"" | head -1 | cut -d' ' -f1; }
    up() { [ -n "$(win "$1")" ]; }
    node() { vctl tree "$1" | grep -F "$2" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'; }
    press() { # press <button> [window's title]
        w=$(win "${2:-Passwords}")
        vctl act "$w" "$(node "$w" "button \"$1\"")" press >/dev/null
    }
    store() { echo "$1" >"$s.new"; mv "$s.new" "$s.say"; }

    # Something to paste with, and to tell what is on the clipboard.
    a=$HEADLESS/clip; rm -rf "$a"; mkdir -p "$a"; echo other >"$a/copy.txt"
    vctl spawn "$TARGET/examples/clip $a" >/dev/null; wait_for 8 win_up clip
    secret() { grep -q x-kde-passwordManagerHint "$a/kinds" 2>/dev/null; }
    no_secret() { ! secret; }

    vctl spawn "$TARGET/examples/passwords-stand-in $s open seen" >/dev/null
    wait_for 10 win_up vergence-passwords || { check 0 "the window opened"; return; }
    wait_for 5 has 'Wi-Fi at the cabin'
    check "$(yes_if "has 'Websites' && has 'Computers' && has 'Example Bank' && has 'Wi-Fi at the cabin'")" "the list, in its groups"
    press 'Example Shop'; wait_for 5 has 'https://shop.example'
    check "$(yes_if "has 'https://shop.example' && has 'Hidden. Show opens it with the password.'")" "an entry, its secrets hidden"
    sleep 0.5; picture Passwords main >/dev/null
    press Show
    check "$(yes_if "wait_for 2 has 'Waiting for your answer'")" "Show waits for the person"
    wait_for 5 has 'Hidden again in'
    check "$(yes_if "has 'Hidden again in' && asked 'part: Both, purpose: Show'")" "then it is shown, for a while"
    sleep 0.3; picture Passwords shown >/dev/null
    vctl tree >"$OUT/shown-tree.txt"
    check "$(yes_if "! grep -qE 'tulip|40 118' '$OUT/shown-tree.txt' && has 'label \"Password\"'")" "and its words are in no tree"
    press 'Example Bank'; wait_for 5 has 'https://bank.example'; press 'Example Shop'; wait_for 5 has 'https://shop.example'
    check "$(yes_if "lacks 'Hidden again in'")" "another chosen: hidden"
    press Show; wait_for 5 has 'Hidden again in'
    began=$(date +%s); wait_for 40 lacks 'Hidden again in'; took=$(($(date +%s) - began))
    check "$(yes_if "[ $took -ge 27 ] && [ $took -le 33 ]")" "by itself after 30 seconds ($took)"
    vctl focus "$(win)" >/dev/null; sleep 0.4
    press Show; wait_for 5 has 'Hidden again in'
    press 'Copy Password'
    check "$(yes_if "wait_for 5 has 'Copied.' && has 'button \"Hide\"'")" "copied while it is shown: said, and still shown"
    vctl minimize "$(win)" >/dev/null; sleep 0.6; vctl restore >/dev/null; sleep 0.6
    check "$(yes_if "lacks 'button \"Hide\"'")" "minimized: hidden"

    vctl focus "$(win)" >/dev/null; sleep 0.4
    press 'Copy Password'; wait_for 5 has 'Copied.'
    check "$(yes_if "wait_for 5 secret && has 'It leaves the clipboard'")" "copied, and marked a secret"
    vctl focus "$(app_index clip)" >/dev/null; sleep 0.4
    rm -f "$a/pasted.txt"; vctl key v >/dev/null; wait_for 5 test -s "$a/pasted.txt"
    check "$(yes_if "grep -qx 'tulip-Harbor-52-quiet' '$a/pasted.txt'")" "and pasted elsewhere"
    vctl key t >/dev/null
    check "$(yes_if "wait_for 5 no_secret && wait_for 5 lacks 'Copied.'")" "something else copied: the window says no more"
    vctl focus "$(win)" >/dev/null; sleep 0.4
    press 'Copy User Name'; sleep 0.6
    check "$(yes_if "no_secret")" "a user name is no secret"

    check "$(yes_if "has 'Backed up Dec' || has 'Backed up Nov' && has '3 changes since'")" "how old the last backup is"
    h=$HEADLESS_HOME; rm -f "$h"/Passwords*
    press 'Back Up…'; wait_for 5 up 'Back Up'; sleep 0.5; press Save 'Back Up'
    wait_for 5 has 'Backed up as'; wait_for 5 has 'Nothing changed since'
    b=$(ls "$h" | grep '^Passwords 20')
    check "$(yes_if "[ \"\$(stat -c %s \"$h/$b\")\" = 40000 ] && asked BackedUp && has 'Backed up today' && has 'Nothing changed since'")" "a backup, all of it, and then it is said to be one"
    sleep 0.3; picture Passwords backed-up >/dev/null

    # Another program's file: two that are new, one that is here, one twice.
    cat >"$h/exported.csv" <<'END'
"url","username","password","httpRealm","formActionOrigin","guid","timeCreated","timeLastUsed","timePasswordChanged"
"https://air.example","pat@mail.example","kite-Meadow-17",,"https://air.example","{1}","1","2","3"
"http://air.example","pat@mail.example","kite-Meadow-17",,"","{2}","1","2","3"
"https://forum.example","pat_88","ferry-Orchard-31","Members",,"{3}","1","2","3"
"https://www.shop.example","pat@mail.example","other-Window-90",,,"{4}","1","2","3"
END
    import() {
        vctl focus "$(win)" >/dev/null; sleep 0.4; vctl key ctrl+shift+i >/dev/null
        wait_for 5 up 'Import Passwords'; vctl focus "$(win 'Import Passwords')" >/dev/null; sleep 0.5
        vctl type 'exported' >/dev/null; sleep 0.4; vctl key Return >/dev/null; wait_for 5 has 'written by Firefox'
    }
    import; sleep 0.3; picture Passwords import >/dev/null
    check "$(yes_if "has 'Import 2 passwords?' && has '1 is here already' && has '1 is in the file twice' && ! asked 'import 0'")" "another program's file: looked at first"
    check "$(yes_if "lacks kite-Meadow && lacks ferry-Orchard")" "and no password of it is shown"
    vctl key Escape >/dev/null; wait_for 5 has 'Nothing was imported'; sleep 0.3; picture Passwords import-left >/dev/null
    check "$(yes_if "has 'is still there, with passwords in it' && has 'button \"Delete the File…\"' && ! asked 'import 0'")" "left: nothing is added, and the file is said to be there still"
    vctl key Escape >/dev/null; wait_for 5 has 'button "Add"'
    check "$(yes_if "has 'button \"Add\"' && [ -s '$h/exported.csv' ]")" "left again: the list, and the file as it was"
    import; press Import; wait_for 5 has '2 passwords were added'; sleep 0.3; picture Passwords imported >/dev/null
    check "$(yes_if "asked 'import 1 2 forum.example' && has 'still holds every one of them' && has '1 is here already'")" "added, and what is said of the file"
    press 'Delete the File…'; wait_for 5 up Delete; sleep 0.4; press Delete Delete; wait_for 5 has 'is deleted'
    check "$(yes_if "[ ! -e '$h/exported.csv' ] && has 'button \"air.example\"' && has 'is deleted'")" "the file is deleted, and they are in the list"

    # And all of them out again, in a file.
    take_out() {
        vctl focus "$(win)" >/dev/null; sleep 0.4; vctl key ctrl+shift+e >/dev/null
        wait_for 5 up Export; sleep 0.4
    }
    find "$h" -name all-of-them.csv -delete
    take_out; picture Export export-ask >/dev/null
    press 'Choose a File…' Export; wait_for 5 up 'Export Passwords'
    vctl focus "$(win 'Export Passwords')" >/dev/null; sleep 0.5
    vctl key ctrl+a >/dev/null; vctl type 'all-of-them.csv' >/dev/null; sleep 0.4; vctl key Return >/dev/null
    wait_for 5 has '9 entries were exported'; sleep 0.3; picture Passwords exported >/dev/null
    at=$(find "$h" -name all-of-them.csv)
    check "$(yes_if "asked Export && [ -s '$at' ] && [ \"\$(stat -c %a '$at')\" = 600 ] && has 'Delete it as soon as'")" "exported to a new file, the person's alone"
    vctl key Escape >/dev/null; wait_for 5 has 'button "Add"'
    # A file that is there is not written over.
    take_out; press 'Choose a File…' Export; wait_for 5 up 'Export Passwords'
    vctl focus "$(win 'Export Passwords')" >/dev/null; sleep 0.5
    vctl key ctrl+a >/dev/null; vctl type 'all-of-them.csv' >/dev/null; sleep 0.4; vctl key Return >/dev/null; sleep 0.8
    press Replace 'Export Passwords'
    wait_for 5 has 'a file with that name already'
    check "$(yes_if "has 'a file with that name already' && [ -s '$at' ]")" "never over a file that is there"

    press Add; wait_for 5 has 'The password made for you'
    vctl type 'library' >/dev/null; sleep 0.5; picture Passwords add >/dev/null
    check "$(yes_if "has 'text field \"Name\" = \"library\"' && ! app_tree vergence-passwords | grep 'text field \"Password\"' | grep -q '= '")" "a new one: typed into, its password told to nobody"
    vctl key Escape >/dev/null; wait_for 5 has 'Discard the new entry?'
    check "$(yes_if "has 'Discard the new entry?'")" "Escape asks before what was typed goes"
    press 'Keep editing' Discard; sleep 0.5
    press Save; wait_for 5 has 'Saved.'
    check "$(yes_if "asked 'put library' && has 'button \"library\"' && has 'Saved.'")" "saved, and chosen"
    press Edit; wait_for 5 has 'button "Replace Password"'
    sleep 0.3; picture Passwords edit >/dev/null
    check "$(yes_if "has 'button \"Replace Password\"' && lacks 'The password made for you'")" "changed: the password stays as it is"
    press Cancel; wait_for 5 has 'button "Remove…"'
    press 'Remove…'; wait_for 5 has 'Remove “library”?'
    sleep 0.5; shot MEM-1 remove >/dev/null
    check "$(yes_if "! vctl windows | grep -q library")" "its name in no window's title"
    press Remove Remove; wait_for 5 lacks 'button "library"'
    check "$(yes_if "asked Remove && lacks 'button \"library\"'")" "removed, after a question"

    press Add; wait_for 5 has 'The password made for you'; vctl type 'lost' >/dev/null; sleep 0.4
    press Cancel; wait_for 5 up Discard
    check "$(yes_if "up Discard")" "a question is up"
    store closed; wait_for 5 has 'Your passwords are closed'
    check "$(yes_if "[ -z '$(win Discard)' ]")" "and goes with what it asked about"
    check "$(yes_if "has 'Your passwords are closed' && has 'was not saved' && lacks 'Example Bank'")" "it closes: nothing is left, and it says what was lost"
    sleep 0.3; picture Passwords closed >/dev/null
    store other; wait_for 5 has 'login password was changed'; sleep 0.3; picture Passwords other >/dev/null
    check "$(yes_if "has 'button \"Go On…\"'")" "a changed login password: what to do"
    store machine; wait_for 5 has 'from another computer'; wait_for 5 has 'or restore a backup, from the File menu'
    sleep 0.3; picture Passwords machine >/dev/null
    check "$(yes_if "has 'button \"Open with Recovery Key…\"' && has 'from the File menu'")" "another computer's: the recovery key, or an older copy"
    store damaged; wait_for 5 has 'button "Go Back…"'; sleep 0.3; picture Passwords damaged >/dev/null
    check "$(yes_if "has 'the newest: Today'")" "a damaged file: an older copy is offered"
    press 'Go Back…'; wait_for 5 has 'Go back to an older copy'; wait_for 5 has 'Before the last change'
    sleep 0.3; picture Passwords back >/dev/null
    check "$(yes_if "has 'Two changes ago' && has 'Three changes ago. Needs the recovery key you had then'")" "the copies there are"
    vctl key Escape >/dev/null; wait_for 5 has 'could not be read'
    check "$(yes_if "has 'could not be read'")" "Escape leaves them"
    press 'Go Back…'; wait_for 5 has 'Before the last change'; press 'Go Back…'
    check "$(yes_if "wait_for 2 has 'Waiting for your answer'")" "going back waits for the person"
    wait_for 5 has 'as they were'
    check "$(yes_if "asked 'Back(Older { counter: 9' && has 'as they were' && has 'Example Bank' && lacks 'Example Shop'")" "and then it is as it was"
    store none; wait_for 5 has 'Keep your passwords here'; sleep 0.3; picture Passwords first >/dev/null
    press 'Restore from a Backup…'; wait_for 5 up 'Restore from a Backup'; sleep 0.5
    vctl focus "$(win 'Restore from a Backup')" >/dev/null; sleep 0.3
    vctl type 'passwords' >/dev/null; sleep 0.4; vctl key Return >/dev/null
    check "$(yes_if "wait_for 5 has 'as they were in the backup' && asked 'restore 32768 40000 7232'")" "where there are none, a backup is restored"
    store none; wait_for 5 has 'Keep your passwords here'
    press 'Start…'; wait_for 5 has 'No passwords yet'
    check "$(yes_if "asked 'SetUp(Make)' && has 'No passwords yet'")" "Start makes a store"
    spstop -f "$TARGET/examples/passwords-stand-in"

    # Closed while an export is asked about: its file goes first.
    vctl spawn "$TARGET/examples/passwords-stand-in $s open seen" >/dev/null
    wait_for 10 win_up vergence-passwords; wait_for 5 has 'Wi-Fi at the cabin'; sleep 0.5
    take_out; press 'Choose a File…' Export; wait_for 5 up 'Export Passwords'
    vctl focus "$(win 'Export Passwords')" >/dev/null; sleep 0.5
    vctl key ctrl+a >/dev/null; vctl type 'left-behind.csv' >/dev/null; sleep 0.4; vctl key Return >/dev/null
    wait_for 5 has 'Exporting…'
    made=$(find "$h" -name left-behind.csv)
    vctl focus "$(win)" >/dev/null; vctl key ctrl+w >/dev/null
    closed() { ! up Passwords; }
    wait_for 5 closed
    check "$(yes_if "[ -n '$made' ] && [ ! -e '$made' ] && closed")" "closed during an export: its file is gone, and the window too"
    spstop -f "$TARGET/examples/passwords-stand-in"

    vctl spawn "$TARGET/examples/passwords-stand-in $s open" >/dev/null
    wait_for 10 win_up vergence-passwords; wait_for 5 asked 'List(0)'; sleep 1
    picture Passwords private >/dev/null
    check "$(yes_if "lacks 'Example Bank'")" "as it is installed, its words are in no tree"
    n=$(python3 -c "
import sys
sys.path.insert(0, '$ROOT/tools/display-suite')
import region
w, h, bpp, rows = region.read('$OUT/private.png')
print(len({bytes(r[x:x + 3]) for r in rows for x in range(0, w * bpp, bpp)}))")
    check "$(yes_if "[ '${n:-99}' = 1 ]")" "and its picture is one color ($n)"
}
