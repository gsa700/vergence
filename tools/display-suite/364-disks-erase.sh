# Disks' Erase window, over made-up disks (nothing real is asked for: the answer
# is a file beside them): offered for the USB stick and not for the disk inside;
# what is lost is named; a name FAT32 cannot have; what is asked; the prompt
# declined, done, and failed. Pictures: page, sheet, waiting, done, failed.
scenario() {
    fixture=$OUT/fixture
    rm -rf "$fixture"; mkdir -p "$fixture"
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
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_DISKS_FIXTURE=$fixture $TARGET/vergence-disks" >/dev/null
    wait_for 10 win_up vergence-disks || { check 0 "Disks opened"; return; }
    has() { vctl tree | grep -qF -- "$1"; }
    # press <button> [window]: in Disks' own window, or the one said.
    press() {
        w=${2:-$(vctl windows | grep 'native "Disks" "vergence-disks"' | head -1 | cut -d' ' -f1)}
        n=$(vctl tree | awk -v w="window $w " '/^window / { on = index($0, w) == 1 } on' | grep -F "button \"$1\"" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
        vctl act "$w" "$n" press >/dev/null
    }
    sheet() { vctl windows | grep 'native "Erase" "vergence-disks"' | head -1 | cut -d' ' -f1; }
    set_in() { # set_in <kind "name"> <action> <value>
        w=$(sheet); n=$(vctl tree "$w" | grep -F "$1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
        vctl act "$w" "$n" "$2" "$3" >/dev/null
    }
    gone() { [ -z "$(sheet)" ]; }
    wait_for 5 has 'Example Stick'
    press "Example NVMe 1TB"; sleep 1
    check "$(yes_if "! has 'Erase this drive'")" "the disk inside is not offered"
    press "Example Stick"
    wait_for 5 has 'Erase this drive'
    check "$(yes_if "has 'Erase this drive'")" "the stick is"
    picture Disks page >/dev/null
    press Eject
    wait_for 5 has 'Example Stick can be unplugged now.'
    check "$(yes_if "has 'Example Stick can be unplugged now.' && [ '$(cat "$fixture/ejected")' = sdx ]")" "Eject, with no partition chosen"
    press "Erase…"
    wait_for 5 has 'Everything on it will be lost: PHOTOS'
    check "$(yes_if "has 'Everything on it will be lost: PHOTOS (FAT32, 32.0 GB)'")" "what is lost is named"
    shot MEM-1 sheet >/dev/null
    set_in 'field "Name"' set 'a:b'
    wait_for 5 has 'is not allowed'
    check "$(yes_if "has 'is not allowed'")" "a name that will not do is said to"
    press Erase "$(sheet)"; sleep 0.5
    check "$(yes_if "[ ! -e '$fixture/asked' ]")" "and nothing is asked with it"
    set_in 'field "Name"' set 'My photos'
    sleep 0.5; press Erase "$(sheet)"
    wait_for 5 has 'Leave the drive plugged in'
    sleep 0.5 # the smaller window drawn
    shot MEM-1 waiting >/dev/null
    check "$(yes_if "[ '$(cat "$fixture/asked")' = 'sdx 41 32010928128 exfat My photos' ]")" "asked ($(cat "$fixture/asked"))"
    echo 'no declined at the prompt' >"$fixture/answer"
    wait_for 5 has 'Everything on it will be lost'
    check "$(yes_if "has 'Everything on it will be lost' && has 'My photos'")" "declined: back at the choices, as they were"
    rm -f "$fixture/answer"
    set_in 'choice "Format"' choose FAT32
    wait_for 5 has 'older cameras'
    press Erase "$(sheet)"
    wait_for 5 has 'Leave the drive plugged in'
    sleep 0.3
    check "$(yes_if "[ '$(cat "$fixture/asked")' = 'sdx 41 32010928128 fat32 MY PHOTOS' ]")" "FAT32, its name in capitals ($(cat "$fixture/asked"))"
    echo 'yes the drive is erased' >"$fixture/answer"
    wait_for 5 has 'The drive is erased'
    check "$(yes_if "has 'one empty FAT32 volume, “MY PHOTOS”'")" "done, and what it has now"
    shot MEM-1 done >/dev/null
    press Done "$(sheet)"
    wait_for 5 gone
    check "$(yes_if gone)" "Done closes it"
    echo 'no The drive was unplugged before it was finished. What was on it is lost.' >"$fixture/answer"
    press "Erase…"; wait_for 5 has 'Everything on it will be lost'
    press Erase "$(sheet)"
    wait_for 5 has 'did not work'
    check "$(yes_if "has 'did not work' && has 'was unplugged before'")" "what went wrong is said"
    shot MEM-1 failed >/dev/null
    # Closed while it waits: Disks itself says how it ended.
    press Close "$(sheet)"; wait_for 5 gone
    rm -f "$fixture/answer"
    press "Erase…"; wait_for 5 has 'Everything on it will be lost'
    press Erase "$(sheet)"; wait_for 5 has 'Leave the drive plugged in'
    vctl key Escape >/dev/null; wait_for 5 gone
    echo 'yes the drive is erased' >"$fixture/answer"
    wait_for 5 has 'Example Stick: The drive is erased.'
    check "$(yes_if "has 'Example Stick: The drive is erased.'")" "closed meanwhile: Disks says how it ended"
}
