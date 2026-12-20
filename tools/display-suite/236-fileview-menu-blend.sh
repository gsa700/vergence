# FileView's context menu, the blend: only what is for the chosen item, in
# one order, Properties last. A folder opens in a new tab from it and is
# added to the sidebar; a picture is made the wallpaper; several items
# chosen go into a new folder together. (What the menu holds for each kind
# of item is the menu's own unit tests; here its new lines are done, each
# reached from the menu's end, as its order is fixed.)
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    # The wallpaper's table is in the file already, as in a person's who has
    # chosen one: Set as Wallpaper changes a table that is there.
    grep -q '^\[wallpaper\]' "$cfg" 2>/dev/null || printf '\n[wallpaper]\nmode = "fill"\n' >> "$cfg"
    rm -f "$HEADLESS_HOME/.local/state/vergence/files-session"
    d=$OUT/menu
    rm -rf "$d"; mkdir -p "$d/inner"
    printf 'x' > "$d/a.txt"
    python3 -I -c '
import struct, sys, zlib
def chunk(t, b): return struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b))
rows = b"".join(b"\x00" + bytes([40, 90, 160]) * 16 for _ in range(16))
open(sys.argv[1], "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 16, 16, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
' "$d/pic.png"
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-files $d" > /dev/null
    wait_for 10 win_up vergence-files || { check 0 "FileView"; printf '%s\n' "$kept" > "$cfg"; return; }
    sleep 1.5
    win() { vctl windows | grep '"vergence-files"' | head -1 | cut -d' ' -f1; }
    # An item's place in the window: its row in the tree, measured from the
    # top of the window's bar (36 points over the window's own place).
    at() { vctl tree "$(win)" | grep -F "\"$1\"" | grep -E ' at -?[0-9.]+,-?[0-9.]+' | head -1 | sed -E 's/.* at (-?[0-9.]+),(-?[0-9.]+) .*/\1 \2/'; }
    # Its menu opened, then a line reached from the menu's end and chosen:
    # menu <item> <ups from the last line>.
    menu() {
        set -- $(app_geo vergence-files) $(at "$1") "$2"
        vctl pointer "$(echo "$1 $5" | awk '{ printf "%d", $1 + $2 + 12 }')" "$(echo "$2 $6" | awk '{ printf "%d", $1 + $2 - 36 + 8 }')" > /dev/null; sleep 0.3
        vctl press right > /dev/null; vctl release right > /dev/null; sleep 0.8
        [ "$7" = look ] && return
        vctl key End > /dev/null; sleep 0.2
        n=0; while [ $n -lt "$7" ]; do vctl key Up > /dev/null; sleep 0.15; n=$((n + 1)); done
        vctl key Return > /dev/null; sleep 0.8
    }
    tabs() { vctl bar "$(win)" | grep -c '^tab '; }
    vctl focus "$(win)" > /dev/null; sleep 0.3
    echo "  .. inner at $(at inner), pic.png at $(at pic.png)" >&2

    # A folder: Open in New Tab is its second line (from the top here).
    menu inner look
    shot MEM-1 folder > /dev/null
    vctl key Down > /dev/null; sleep 0.15; vctl key Down > /dev/null; sleep 0.15
    vctl key Return > /dev/null; sleep 0.8
    check "$(yes_if "[ \"\$(tabs)\" = 2 ]")" "a folder's menu: Open in New Tab opens it beside this one ($(tabs) tabs)"
    vctl key ctrl+w > /dev/null; sleep 0.6

    # Add to Sidebar: above Copy Path, Open in Terminal, Make Link and Properties.
    menu inner 4
    wait_for 5 grep -qF "$d/inner" "$cfg"
    check "$(yes_if "grep -F 'favorites' '$cfg' | grep -qF '$d/inner'")" "Add to Sidebar keeps the folder with the favorites"

    # A picture: Set as Wallpaper, above Copy Path, Make Link and Properties.
    menu pic.png look
    shot MEM-1 picture > /dev/null
    vctl key Escape > /dev/null; sleep 0.4
    menu pic.png 3
    wait_for 5 grep -qF "$d/pic.png" "$cfg"
    check "$(yes_if "[ \"\$(grep -c '^\\[wallpaper\\]' \"$cfg\")\" = 1 ] && ! grep -qx 'wallpaper' \"$cfg\"")" "and it is kept in the wallpaper's table, under its one header"
    check "$(yes_if "grep -E '^image *=' '$cfg' | grep -qF '$d/pic.png'")" "a picture's menu: Set as Wallpaper makes it the desktop's ($(grep -E '^image *=' "$cfg" | head -1 | cut -c1-60))"

    # Several chosen: New Folder with Selection, above Copy Path and Properties.
    vctl focus "$(win)" > /dev/null; sleep 0.3
    vctl key ctrl+a > /dev/null; sleep 0.4
    menu a.txt look
    shot MEM-1 several > /dev/null
    vctl key Escape > /dev/null; sleep 0.4
    menu a.txt 2
    wait_for 8 test -e "$d/New folder/a.txt"
    check "$(yes_if "[ -e '$d/New folder/a.txt' ] && [ -e '$d/New folder/pic.png' ] && [ -d '$d/New folder/inner' ] && [ ! -e '$d/a.txt' ]")" "several chosen: New Folder with Selection moves them into a new folder together"
    pid=$(vctl windows | grep '"vergence-files"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    printf '%s\n' "$kept" > "$cfg"
}
