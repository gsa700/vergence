# Settings > Mouse > Smooth scrolling, in Navigate: off, a notch of the wheel
# moves a page at once, 60 points as in every app; turned on with the switch,
# a page opened then glides as far in several steps, and one already open does
# once it goes to another site; off again, the next page jumps. Skipped where
# WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    rm -f "$HEADLESS_HOME/.local/state/vergence/navigate-tabs"
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    printf '%s\n' "$kept" | grep -v '^smooth-scroll' >"$cfg"
    port=$(free_port)
    python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$ROOT/tools/display-suite/web" >/dev/null 2>&1 &
    srv=$!
    here="http://127.0.0.1:$port/wheel-steps.html"
    there="http://localhost:$port/wheel-steps.html"
    done_with() { kill "$srv" 2>/dev/null; printf '%s\n' "$kept" >"$cfg"; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; done_with; return; }
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    begins() { i=0; while ! nav_title | grep -q "^$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; nav_title | grep -q "^$1"; }
    open() { vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $1" >/dev/null; begins "wheel ready"; sleep 1; }
    close() { spstop -f "$TARGET/vergence-browser( |$)"; sleep 0.5; }
    middle() {
        vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null
        set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
        vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null; sleep 0.3
    }
    # One notch: the steps it took, and where it ended.
    notch() {
        middle; was=$(nav_title)
        vctl wheel 1 >/dev/null
        i=0; while [ "$(nav_title)" = "$was" ] && [ $i -lt 40 ]; do sleep 0.1; i=$((i + 1)); done
        echo "notch: was '$was', now '$(nav_title)' after $i" >>"$OUT/notches.txt"
        nav_title | sed -nE 's/^wheel ([0-9]+) to ([0-9]+).*/\1 \2/p'
    }
    set_win() { vctl windows | grep '"vergence-settings"' | head -1 | cut -d' ' -f1; }
    flip() {
        n=$(vctl tree "$(set_win)" | grep 'switch "Smooth scrolling"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
        vctl act "$(set_win)" "$n" press >/dev/null
        # The server looks at the files each second, then tells every program.
        sleep 3
    }

    open "$here#$there" || { check 0 "Navigate opens the page ($(nav_title))"; done_with; return; }
    set -- $(notch) 0 0; off=$1 far=$2
    check "$(yes_if "[ '$off' = 1 ] && [ '$far' -ge 59 ] && [ '$far' -le 61 ]")" "off: a notch moves the page at once, 60 points ($off step, to $far)"

    vctl spawn "$TARGET/vergence-settings --page mouse" >/dev/null
    i=0; while [ -z "$(set_win)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 1; shot MEM-1 switch >/dev/null
    flip
    check "$(yes_if "grep -q '^smooth-scroll = true' '$cfg'")" "the switch turns it on"

    # The open page, gone to another site by its click.
    middle; vctl press left >/dev/null; vctl release left >/dev/null
    begins "wheel ready"; sleep 1.5
    set -- $(notch) 0 0
    check "$(yes_if "[ '$1' -ge 3 ] && [ '$2' = '$far' ]")" "a page already open glides once at another site, as far ($1 steps, to $2)"
    close
    open "$here"
    set -- $(notch) 0 0
    check "$(yes_if "[ '$1' -ge 3 ] && [ '$2' = '$far' ]")" "a page opened now glides, as far ($1 steps, to $2)"

    flip
    close
    open "$here"
    set -- $(notch) 0 0
    check "$(yes_if "[ '$1' = 1 ] && [ '$2' = '$far' ]")" "off again: at once ($1 step, to $2)"
    done_with
}
