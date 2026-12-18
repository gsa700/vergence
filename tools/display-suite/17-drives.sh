# Drives milestone 1, step 5: one drive list, kept by the server. A disk
# image (vergence-harness iso) mounted through the server (vbus drive image)
# is in the server's list (vctl drives) and in FileView's Locations with its
# eject button; FileView's eject button lets it go: gone from the server's
# list and from FileView's sidebar. FreeBSD: the media helper must be
# installed (sudo tools/install.sh) and the user in its group. The name
# shown is the volume's label on Linux (udisks), the file's on FreeBSD (the
# helper's /mnt/<name>): matched without regard to case.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    rm -f "$home/.local/state/vergence/files-session"
    mkdir -p "$home/.config/vergence"
    printf '[files]\n' > "$home/.config/vergence/desktop.toml"
    # The image's name is this run's own (VSUITE, or VSUITE_NAME in a run with
    # VERGENCE_SUITE_SLOT): the drive list is the machine's, so a run of the
    # suite beside this one shows here too, and neither may put away or count
    # the other's image. Matched as a whole word for the same reason.
    label=VSUITE${VERGENCE_SUITE_SLOT:+_$(printf %s "$VERGENCE_SUITE_SLOT" | tr a-z A-Z)}
    # A run that failed half way may have left its image mounted: put away first.
    sleep 2.5
    for left in $(vctl drives | grep -iw "$label" | cut -f1); do "$TARGET/vbus" drive eject "$left" >/dev/null 2>&1; done
    iso=$OUT/$(printf %s "$label" | tr A-Z a-z).iso
    "$HARNESS" iso "$iso" "$label" >/dev/null || { check 0 "an ISO made"; return; }
    # Two runs of the suite mounting an image in the same moment are offered
    # the same free loop device, and the system refuses one of them (busy):
    # asked again, it gets the next.
    k=0
    while :; do
        r=$("$TARGET/vbus" drive image "$iso" 2>&1)
        case $r in *"loop device"*"resource busy"*) k=$((k + 1)); [ $k -lt 5 ] && { sleep 1; continue; } ;; esac
        break
    done
    at=$(echo "$r" | sed -n 's/^done: //p')
    check "$(yes_if "[ -n '$at' ]")" "a disk image mounted through the server: $r"
    [ -n "$at" ] || return
    sleep 2.5
    check "$(yes_if "vctl drives | grep -q \"^$at	Image	mounted	ejectable\"")" "in the server's list: $(vctl drives | grep -iw "$label" | cut -f1-3 | tr '\t' ' ')"
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-files $home" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-files"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    w=$(vctl windows | grep '"vergence-files"' | head -1 | cut -d' ' -f1)
    check "$(yes_if "vctl tree '$w' | grep -qiw 'button \"Eject $label\"'")" "in FileView's Locations, with its eject button"
    shot MEM-1 mounted >/dev/null
    n=$(vctl tree "$w" | grep -iw "button \"Eject $label\"" | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    vctl act "$w" "$n" press >/dev/null
    sleep 3
    check "$(yes_if "! vctl drives | grep -qiw $label && ! grep -qiw $label /proc/mounts 2>/dev/null && ! mount -p 2>/dev/null | grep -qiw $label")" "FileView's eject button: gone from the system and the server's list"
    check "$(yes_if "! vctl tree '$w' | grep -qiw $label")" "and from FileView's sidebar"
}
