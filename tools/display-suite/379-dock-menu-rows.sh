# An application's own rows in its Dock icon's menu: Remote's saved computers,
# above a line, with Remote closed; one picked connects, and picked again brings
# its window forward. A row that is no row is left out, an application with none
# has the menu it had, and one for a computer that is not on the list asks.
# Pictures: menu, plain.
scenario() {
    home=$HEADLESS_HOME cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    list=$home/.config/vergence/remote-machines apps=$home/.local/share/applications rows=$home/.local/state/vergence/dock/vergence-remote-viewer
    mkdir -p "$home/.config/vergence" "$apps"
    kept=$(cat "$cfg" 2>/dev/null)
    pins='pinned = ["vergence-remote-viewer", "vergence-calc"]'
    if grep -qx '\[shelf\]' "$cfg" 2>/dev/null; then
        printf '%s\n' "$kept" | awk -v pins="$pins" '/^\[shelf\]$/ { print; print pins; on = 1; next }
            /^\[/ { on = 0 } on && /^pinned *=/ { next } { print }' >"$cfg"
    else
        printf '%s\n\n[shelf]\n%s\n' "$kept" "$pins" >"$cfg"
    fi
    sed "s|^Exec=vergence|Exec=$TARGET/vergence|" "$ROOT/data/applications/vergence-remote-viewer.desktop" >"$apps/vergence-remote-viewer.desktop"
    rm -f "$rows"
    printf 'localhost\nuser@station.invalid\na@twin.invalid\nb@twin.invalid\nuser@a-computer-with-a-long-name.somewhere.invalid\n' >"$list"
    back() { printf '%s\n' "$kept" >"$cfg"; rm -f "$list" "$rows" "$apps/vergence-remote-viewer.desktop"; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; back; return; }
    sleep 1
    over() { # over <name>: a right click on its icon
        vctl key Escape >/dev/null
        # shellcheck disable=SC2046
        set -- $(vctl shelf | grep -E "^[0-9]+ .*\"$1\"" | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+)$/\1 \2/')
        vctl pointer $(($1 + 20)) $(($2 + 20)) >/dev/null; sleep 0.3
        vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.6
        vctl menu >"$OUT/menu.txt"
    }
    pick() { # pick <label>
        # shellcheck disable=SC2046
        vctl pointer $(grep -F "\"$1\" at" "$OUT/menu.txt" | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+)$/\1 \2/') >/dev/null; sleep 0.3
        vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.5
    }
    names() { sed -E 's/ at -?[0-9]+,-?[0-9]+$//' "$OUT/menu.txt" | tr '\n' ' '; }
    sessions() { vctl windows | grep '"vergence-remote-viewer"' | grep -c '— Vergence Remote'; }
    one() { [ "$(sessions)" = 1 ]; }
    said() { vctl tree | grep -qF -- "$1"; }

    over "Vergence Remote"
    check "$(yes_if "head -1 '$OUT/menu.txt' | grep -q '^\"Open\"' && ! grep -qx -- - '$OUT/menu.txt'")" "before Remote has been open: the menu every icon has"
    vctl key Escape >/dev/null
    vctl spawn "$TARGET/vergence-remote-viewer" >/dev/null; wait_for 10 win_up vergence-remote-viewer; sleep 0.5
    check "$(yes_if "[ -s '$rows' ] && [ \"\$(stat -c %a '$rows')\" = 600 ]")" "Remote gives the Dock its list, for this person alone"
    spstop -f "$TARGET/vergence-remote-viewer"; sleep 0.5

    over "Vergence Remote"; shot MEM-1 menu >/dev/null
    printf '%s' '"localhost" "station" "a@twin.invalid" "b@twin.invalid" "a-computer-with-a-long-name" - "Open" ' >"$OUT/wanted"
    names >"$OUT/names"
    check "$(yes_if "grep -qF -- \"\$(cat '$OUT/wanted')\" '$OUT/names'")" "with Remote closed: its computers, a line, and then as ever"
    pick localhost; wait_for 10 one; sleep 1.5
    check "$(yes_if "one && vctl remote list | grep -qE 'frames [1-9]'")" "one picked: connected, with no question"
    vctl spawn "$TARGET/vergence-calc" >/dev/null; wait_for 8 win_up vergence-calc; sleep 0.5
    vctl focus "$(app_index vergence-calc)" >/dev/null; sleep 0.3
    over "Vergence Remote"; pick localhost; sleep 1.5
    check "$(yes_if "one && vctl windows | tail -1 | grep -q '— Vergence Remote'")" "picked again: the same window, in front"
    over Calculator; shot MEM-1 plain >/dev/null
    check "$(yes_if "head -1 '$OUT/menu.txt' | grep -q '^\"New window\"' && ! grep -qx -- - '$OUT/menu.txt'")" "an application with no rows: its menu as it was"
    vctl key Escape >/dev/null
    spstop -f "$TARGET/vergence-remote-viewer"; spstop -f "$TARGET/vergence-calc"; sleep 0.5

    # What is no row, and one for a stranger's computer.
    printf 'an option\t--command\nno argument\nodd\tvergence-remote:user@stranger.invalid\n' >"$rows"
    over "Vergence Remote"; names >"$OUT/names"
    check "$(yes_if "grep -q '^\"odd\" - \"Open\"' '$OUT/names'")" "what is no row is left out"
    pick odd; wait_for 8 said 'Connect to user@stranger.invalid?'
    check "$(yes_if "said 'Connect to user@stranger.invalid?' && [ $(sessions) = 0 ]")" "one for a computer that is not on the list asks"
    spstop -f "$TARGET/vergence-remote-viewer"
    back
}
