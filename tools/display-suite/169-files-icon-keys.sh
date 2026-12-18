# File Viewer's icon view: Down moves to the icon directly below, Up back,
# however wide the sidebar (the icons to a row from the folder's own width,
# told by the toolkit: Program::scroll_span). Was a 160 pt sidebar assumed:
# Down went 8 on where 6 fit.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    d=$OUT/icons; rm -rf "$d"; mkdir -p "$d"
    i=0; while [ $i -lt 60 ]; do : > "$d/file-$(printf %02d $i).txt"; i=$((i + 1)); done
    # [files] with view = "icons" (and a sidebar width): under its header if
    # there is one (a second [files] makes the whole file invalid).
    files_cfg() {
        if grep -qx '\[files\]' "$cfg" 2>/dev/null; then
            printf '%s\n' "$kept" | awk -v w="$1" '/^\[files\]$/ { print; print "view = \"icons\""; if (w != "") print "sidebar-width = " w; on = 1; next }
                /^\[/ { on = 0 } on && /^(view|sidebar-width) *=/ { next } { print }' > "$cfg"
        else
            { printf '%s\n\n[files]\nview = "icons"\n' "$kept"; [ -n "$1" ] && printf 'sidebar-width = %s\n' "$1"; } > "$cfg"
        fi
    }
    win() { vctl windows | grep '"vergence-files"' | head -1 | cut -d' ' -f1; }
    # An icon's place: "x y" of button "NAME".
    at() { vctl tree "$(win)" | grep -F "button \"$1\"" | head -1 | sed -E 's/.* at (-?[0-9.]+),(-?[0-9.]+) .*/\1 \2/'; }
    chosen() { vctl tree "$(win)" | grep -E 'button "file-[0-9]+\.txt"' | grep -E 'selected|chosen' | head -1 | sed -E 's/.*button "([^"]+)".*/\1/'; }
    # The icon below one: the same x, the next row's y.
    below() {
        set -- $(at "$1")
        vctl tree "$(win)" | grep -E 'button "file-[0-9]+\.txt"' | sed -E 's/.*button "([^"]+)".* at (-?[0-9.]+),(-?[0-9.]+) .*/\2 \3 \1/' \
            | awk -v x="$1" -v y="$2" '$1 == x && $2 > y { print $2, $3 }' | sort -n | head -1 | cut -d' ' -f2
    }
    one() { # one <sidebar width or ""> <label>
        files_cfg "$1"
        vctl spawn "$TARGET/vergence-files $d" >/dev/null
        wait_for 10 win_up vergence-files; sleep 1.5
        w=$(win)
        vctl focus "$w" >/dev/null; sleep 0.3
        n=$(vctl tree "$w" | grep -F 'button "file-01.txt"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
        vctl act "$w" "$n" press >/dev/null; sleep 0.5
        want=$(below file-01.txt)
        vctl key Down >/dev/null; sleep 0.5
        got=$(chosen)
        check "$(yes_if "[ -n '$want' ] && [ '$got' = '$want' ]")" "$2: Down from file-01.txt goes to the one below, $want ($got)"
        vctl key Up >/dev/null; sleep 0.5
        got=$(chosen)
        check "$(yes_if "[ '$got' = file-01.txt ]")" "$2: Up comes back ($got)"
        pid=$(vctl windows | grep '"vergence-files"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
        sleep 0.8
    }
    one "" "the sidebar as it comes"
    one 420 "the sidebar pulled to 420"
    printf '%s\n' "$kept" > "$cfg"
}
