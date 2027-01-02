#!/bin/sh
# Run as the live session starts (dracut, before the system on the stick takes
# over). The stick is found by its label, and a disk inside the computer with
# that label may be taken in its place: then the session, and what is installed
# from it, is whatever that disk holds. With more than one such disk the person
# is asked.

# The disks with the label $1, each once (a stick has it twice: the whole and
# its first part).
labeled() {
    for dev in $(blkid -c /dev/null -t "LABEL=$1" -o device); do
        at=$(readlink -f "/sys/class/block/${dev##*/}")
        [ ! -e "$at/partition" ] || at=${at%/*}
        case ${at##*/} in
            loop* | dm-* | ram* | zram*) ;;
            *) echo "$at" ;;
        esac
    done | sort -u
}

one_stick() {
    label=$(getarg root=)
    label=${label#live:CDLABEL=}
    disks=$(labeled "$label")
    # A disk inside is there sooner than a stick: time for that one to appear.
    case $disks in
        */usb*) ;;
        *) sleep 5; udevadm settle --timeout=10; disks=$(labeled "$label") ;;
    esac
    [ "$(echo "$disks" | wc -l)" -gt 1 ] || return 0
    {
        printf '\n\nMore than one disk says it is this Vergence stick:\n\n'
        for at in $disks; do
            case $at in */usb*) where="connected by USB" ;; *) where="inside this computer" ;; esac
            model=$(tr -cd '[:alnum:] ._-' 2>/dev/null < "$at/device/model" | sed 's/  *$//')
            printf '    %s  %s, %s\n' "${at##*/}" "${model:-unnamed}" "$where"
        done
        printf '\nVergence may have started from either of them. If you did not expect this,\n'
        printf 'turn the computer off and take the other one out.\n'
    } > /dev/console
    while :; do
        printf '\nTo start all the same, type yes: ' > /dev/console
        read -r said < /dev/console || sleep 5
        [ "$said" != yes ] || break
    done
}
one_stick
