# Disks' Write Image window, over made-up disks (nothing real is asked for: the
# answer, and how far it is, are files beside them): FileView's line for an image
# file opens it alone; the drive chosen; an image that is only for discs, one too
# large and one that is packed; what is asked; how far it is; Cancel; done; and
# closed meanwhile, a notice says how it ended. Pictures: menu, sheet, writing,
# checking, done, canceled, discs, notice.
scenario() {
    fixture=$OUT/fixture; files=$OUT/images
    rm -rf "$fixture" "$files"; mkdir -p "$fixture" "$files"
    cat "$ROOT/crates/vergence-disks/testdata/disks.txt" - >"$fixture/disks.txt" <<EOF
disk=sdx
kind=External
bus=USB
model=Example Stick
size=32010928128
seq=41
scheme=MBR
part=sdx1
index=1
start=1048576
part-size=32009879552
fs=FAT32
label=PHOTOS
ptype=FAT32
mount=/run/media/me/PHOTOS
EOF
    # An installer as they are now: a disc and a disk at once. And one of discs alone.
    installer="$files/example-live-x86_64.iso"
    truncate -s 4000000000 "$installer" "$files/old-disc.iso"
    printf '\125\252' | dd of="$installer" bs=1 seek=510 conv=notrunc 2>/dev/null
    for f in "$installer" "$files/old-disc.iso"; do printf CD001 | dd of="$f" bs=1 seek=32769 conv=notrunc 2>/dev/null; done
    truncate -s 64000000000 "$files/whole-disk.img"
    printf '\375' >"$files/packed.img"; printf '7zXZ\0....' >>"$files/packed.img"

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    has() { vctl tree | grep -qF -- "$1"; }
    sheet() { vctl windows | grep "native \"${1:-Write Image}\" \"vergence-disks\"" | head -1 | cut -d' ' -f1; }
    press() { # press <button> [window's title]
        w=$(sheet "${2:-}")
        n=$(vctl tree "$w" | grep -F "button \"$1\"" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
        vctl act "$w" "$n" press >/dev/null
    }
    gone() { [ -z "$(sheet)" ]; }
    far() { echo "$1" >"$fixture/far.new"; mv "$fixture/far.new" "$fixture/far"; }
    opened() { # opened <image>
        rm -f "$fixture/answer" "$fixture/far" "$fixture/asked" "$fixture/canceled"
        vctl spawn "env VERGENCE_DISKS_FIXTURE=$fixture $TARGET/vergence-disks --write $files/$1" >/dev/null
        wait_for 10 win_up vergence-disks || check 0 "the window opened"
        sleep 0.5
    }

    # Disks' own window first, large: its size is remembered, and is not the sheet's.
    vctl spawn "env VERGENCE_DISKS_FIXTURE=$fixture $TARGET/vergence-disks" >/dev/null
    wait_for 10 win_up vergence-disks || check 0 "Disks opened"
    sleep 0.5; spstop -f "$TARGET/vergence-disks"
    shut() { [ -z "$(sheet Disks)" ]; }
    wait_for 5 shut || check 0 "Disks closed"

    vctl spawn "env PATH=$TARGET:$PATH VERGENCE_DISKS_FIXTURE=$fixture $TARGET/vergence-files $files" >/dev/null
    wait_for 10 win_up vergence-files || { check 0 "FileView opened"; return; }
    wait_for 5 has example-live; sleep 1
    f=$(app_index vergence-files)
    n=$(vctl tree "$f" | grep -F 'example-live-x86_64.iso' | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
    vctl act "$f" "$n" press >/dev/null; sleep 0.5
    set -- $(app_geo vergence-files)
    vctl pointer $(($1 + 330)) $(($2 + 118)) >/dev/null; sleep 0.2
    vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.8
    shot MEM-1 menu >/dev/null
    vctl tree >"$OUT/menu-tree.txt"
    vctl pointer $(($1 + 395)) $(($2 + 445)) >/dev/null; sleep 0.3
    vctl press left >/dev/null; vctl release left >/dev/null
    wait_for 10 win_up vergence-disks
    check "$(yes_if "win_up vergence-disks")" "FileView's line opens the window"
    wait_for 5 has 'Everything on it will be lost'
    check "$(yes_if "has 'Write “example-live-x86_64.iso” to a drive?' && has 'Everything on it will be lost: PHOTOS (FAT32, 32.0 GB)'")" "the image, and what is lost"
    check "$(yes_if "[ '$(vctl windows | grep -c '"vergence-disks"')' = 1 ]")" "alone, without Disks' own"
    sleep 0.6; shot MEM-1 sheet >/dev/null
    set -- $(app_geo vergence-disks)
    check "$(yes_if "[ '${3:-0}' = 460 ] && [ '${4:-999}' -lt 320 ]")" "as large as its words, not as Disks was (${3:-}x${4:-})"
    press Write
    wait_for 5 has 'Your password is asked for first'
    sleep 0.6; shot MEM-1 waiting >/dev/null
    check "$(yes_if "[ '$(cat "$fixture/asked")' = 'sdx 41 32010928128 4000000000 example-live-x86_64.iso' ]")" "asked ($(cat "$fixture/asked"))"
    far 'writing 4000000'; sleep 5; far 'writing 1240000000'
    wait_for 5 has 'Writing: 1.2 of 4.0 GB'
    check "$(yes_if "has 'Writing: 1.2 of 4.0 GB' && has 'left'")" "how far it is, and how long still"
    sleep 0.6; shot MEM-1 writing >/dev/null
    far 'checking 3000000000'
    wait_for 5 has 'Checking: 3.0 of 4.0 GB'
    check "$(yes_if "has 'Checking: 3.0 of 4.0 GB'")" "then it is checked"
    sleep 0.6; shot MEM-1 checking >/dev/null
    echo 'yes the image is on the drive' >"$fixture/answer"
    wait_for 5 has 'safe to remove'
    check "$(yes_if "has '“example-live-x86_64.iso” is on “Example Stick”' && has 'The drive is safe to remove.'")" "done"
    sleep 0.6; shot MEM-1 done >/dev/null
    press Done; wait_for 5 gone
    check "$(yes_if gone)" "Done closes it"

    opened old-disc.iso
    wait_for 5 has 'made for discs'
    check "$(yes_if "has 'made for discs'")" "one that is only for discs: said, and allowed"
    sleep 0.6; shot MEM-1 discs >/dev/null
    press Write; wait_for 5 has 'Your password'
    echo 'no declined at the prompt' >"$fixture/answer"
    wait_for 5 has 'Everything on it will be lost'
    check "$(yes_if "has 'Everything on it will be lost'")" "declined: back at the choice"
    rm -f "$fixture/answer"
    press Write; wait_for 5 has 'Your password'
    far 'writing 900000000'; wait_for 5 has 'Writing: 900'
    press Cancel; wait_for 5 test -e "$fixture/canceled"
    check "$(yes_if "[ -e '$fixture/canceled' ]")" "Cancel is passed on"
    echo 'no Writing was canceled. What was on it is lost, and it has to be erased before it can be used.' >"$fixture/answer"
    wait_for 5 has 'has to be erased'
    check "$(yes_if "has 'Writing was canceled' && has 'Erase…'")" "canceled: what that means, and Erase"
    sleep 0.6; shot MEM-1 canceled >/dev/null
    press Erase…; wait_for 5 has 'Erase “Example Stick”?'
    check "$(yes_if "has 'Erase “Example Stick”?'")" "which opens the Erase window"
    press Cancel Erase; sleep 0.5; press Close; wait_for 5 gone

    opened whole-disk.img
    wait_for 5 has 'does not fit'
    check "$(yes_if "has 'The image is 64 GB and the drive 32 GB: it does not fit.'")" "one that is too large"
    press Write; sleep 0.5
    check "$(yes_if "[ ! -e '$fixture/asked' ]")" "is not asked for"
    press Cancel; wait_for 5 gone
    opened packed.img
    wait_for 5 has 'Unpack it first'
    check "$(yes_if "has 'Unpack it first'")" "one that is packed"
    press Close; wait_for 5 gone

    # Two of them: the person chooses, and again when the chosen one is gone.
    cp "$fixture/disks.txt" "$fixture/one"
    { cat "$fixture/one"; sed -n '/^disk=sdx/,$p' "$fixture/one" | sed 's/sdx/sdy/; s/^seq=41/seq=42/; s/PHOTOS/MUSIC/'; } >"$fixture/two"
    cp "$fixture/two" "$fixture/disks.txt"
    opened example-live-x86_64.iso
    wait_for 5 has 'Choose the drive.'
    check "$(yes_if "has 'Choose the drive.'")" "of two, none is chosen by itself"
    sleep 0.6; shot MEM-1 two >/dev/null
    press Write; sleep 0.5
    check "$(yes_if "[ ! -e '$fixture/asked' ]")" "and nothing is asked for"
    w=$(sheet); n=$(vctl tree "$w" | grep -F 'choice "Drive"' | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
    vctl act "$w" "$n" choose 'Example Stick, 32.0 GB (sdy)' >/dev/null
    wait_for 5 has 'will be lost: MUSIC'
    check "$(yes_if "has 'will be lost: MUSIC'")" "one is chosen"
    cp "$fixture/one" "$fixture/disks.txt"
    wait_for 8 has 'Choose the drive.'
    sleep 3
    check "$(yes_if "has 'Choose the drive.'")" "gone: the other does not take its place"
    press Cancel; wait_for 5 gone

    opened example-live-x86_64.iso
    press Write; wait_for 5 has 'Your password'
    far 'writing 100000000'; wait_for 5 has 'Writing: 100'
    vctl focus "$(sheet)" >/dev/null; sleep 0.3
    vctl key Escape >/dev/null; wait_for 5 gone
    check "$(yes_if "gone && [ -n '$(spgrep vergence-disks)' ]")" "closed meanwhile: it goes on"
    echo 'yes the image is on the drive' >"$fixture/answer"
    sleep 1.5
    shot MEM-1 notice >/dev/null
    over() { [ -z "$(spgrep vergence-disks)" ]; }
    wait_for 5 over
    check "$(yes_if over)" "and the program ends with it"

    vctl spawn "env VERGENCE_DISKS_FIXTURE=$fixture $TARGET/vergence-disks" >/dev/null
    wait_for 10 win_up vergence-disks
    wait_for 5 has 'Example Stick'
    press 'Example Stick' Disks; wait_for 5 has 'Write Image…'
    check "$(yes_if "has 'Write Image…'")" "a drive's page in Disks has it"
    sleep 0.5; shot MEM-1 page >/dev/null
    press 'Write Image…' Disks; wait_for 5 win_up 'Write Image'
    check "$(yes_if "win_up 'Write Image'")" "and asks for the file"
    sleep 0.6; shot MEM-1 choose >/dev/null

    # FileView's other line: a drive erased, by where it is mounted; closed meanwhile.
    rm -f "$fixture/answer" "$fixture/asked"
    vctl spawn "env VERGENCE_DISKS_FIXTURE=$fixture $TARGET/vergence-disks --erase /run/media/me/PHOTOS" >/dev/null
    wait_for 10 has 'Erase “Example Stick”?'
    check "$(yes_if "has 'Erase “Example Stick”?'")" "a drive is erased from where it is mounted"
    press Erase Erase; wait_for 5 has 'Erasing “Example Stick”'
    vctl focus "$(sheet Erase)" >/dev/null; sleep 0.3; vctl key Escape >/dev/null
    no_erase() { [ -z "$(sheet Erase)" ]; }
    wait_for 5 no_erase
    echo 'yes the drive is erased' >"$fixture/answer"; sleep 1.5
    shot MEM-1 erased >/dev/null
    rm -rf "$files"
}
