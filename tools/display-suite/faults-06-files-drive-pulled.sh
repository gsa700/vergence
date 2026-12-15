# File Viewer showing a USB stick that is pulled (hostile input milestone
# 1, B3): the stick's folder empties under it; the window keeps answering
# and no longer lists what was on it.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    usb=$FAULTS/gone
    echo song > "$usb/song.flac"
    echo photo > "$usb/holiday.jpg"
    vctl spawn "$TARGET/vergence-files $usb" >/dev/null
    wait_for 10 win_up vergence-files
    check "$(yes_if "wait_for 5 says vergence-files holiday.jpg")" "the stick's files are listed"
    unplug
    check "$(yes_if "responds vergence-files")" "File Viewer keeps answering"
    check "$(yes_if "wait_for 5 not says vergence-files holiday.jpg")" "its files are no longer listed"
}
