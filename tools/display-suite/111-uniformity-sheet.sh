# Uniformity milestone 1, step 1b: a picture of every app's window, in
# light and dark, at scale 1 and about 2, for the side-by-side sheet (the
# same kind of control across apps: lists, selected rows, headings,
# status words, toolbars). Checks only that each window opened and was
# pictured; the sheet is for a person to look at
# (tools/lab/uniformity-sheet.py makes it from $OUT).
scenario() {
    home=$HOME/.cache/vergence-headless/home
    cfg=$home/.config/vergence/desktop.toml
    d=$OUT/files
    mkdir -p "$d/Documents" "$d/Music" "$d/Pictures"
    printf 'Rack notes\n\nThe UPS carries 259 W.\n' > "$d/notes.txt"
    printf 'def watts(o):\n    return o["load"] * 1.0\n' > "$d/rack.py"
    cp "$ROOT/docs/Vergence-Whitepaper.pdf" "$d/Documents/"
    shotpng=$ROOT/docs/screenshots/desktop.jpg
    [ -n "$shotpng" ] && cp "$shotpng" "$d/Pictures/screen.jpg"
    # Each app: <name>|<title to wait for, as vctl windows shows it>|<command>.
    apps="files|vergence-files|env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-files $d
settings|vergence-settings|$TARGET/vergence-settings
hw|vergence-hw|env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-hw
disks|vergence-disks|$TARGET/vergence-disks
reader|vergence-reader|env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-reader $d/Documents/Vergence-Whitepaper.pdf
closeup|vergence-closeup|env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-closeup $d/Pictures/screen.jpg
edit|vergence-edit|$TARGET/vergence-edit $d/rack.py
calc|vergence-calc|$TARGET/vergence-calc
albumwall|vergence-albumwall|env VERGENCE_SOUND_OFF=pace $TARGET/vergence-albumwall
remote-viewer|vergence-remote-viewer|$TARGET/vergence-remote-viewer
term|vergence-term|$TARGET/vergence-term"
    kept=$(cat "$cfg" 2>/dev/null)
    for style in light dark; do
        for screen in "1920x1080 531x299@60:1" "3840x2160 600x340@60:2"; do
            spec=${screen%:*}
            scale=${screen##*:}
            printf '%s\n' "$kept" | awk '/^\[/ { skip = ($0 == "[appearance]") } !skip' > "$cfg"
            printf '\n[appearance]\ncolor-scheme = "%s"\n' "$style" >> "$cfg"
            headless "$spec" || { check 0 "headless session ($style, scale $scale)"; continue; }
            printf '%s\n' "$apps" | while IFS='|' read -r name class cmd; do
                vctl spawn "$cmd" >/dev/null
                i=0; while ! vctl windows | grep -q "\"$class\""; do sleep 0.2; i=$((i + 1)); [ $i -gt 60 ] && break; done
                sleep 3
                idx=$(vctl windows | grep "\"$class\"" | head -1 | cut -d' ' -f1)
                pid=$(vctl windows | grep "\"$class\"" | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
                if [ -z "$idx" ]; then
                    check 0 "$style x$scale: $name opened"
                    continue
                fi
                rm -f "$SHOTS/window-$idx.png"
                vctl picture "$idx" >/dev/null
                j=0; while [ ! -s "$SHOTS/window-$idx.png" ] && [ $j -lt 80 ]; do sleep 0.1; j=$((j + 1)); done
                sleep 0.3
                cp "$SHOTS/window-$idx.png" "$OUT/$name-$style-x$scale.png" 2>/dev/null
                check "$(yes_if "[ -s \"$OUT/$name-$style-x$scale.png\" ]")" "$style x$scale: $name pictured"
                vctl tree > "$OUT/$name-$style-x$scale.tree.txt" 2>/dev/null
                case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
                sleep 0.8
            done
        done
    done
    printf '%s\n' "$kept" > "$cfg"
}
