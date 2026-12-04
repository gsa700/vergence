# Settings > Shell: the prompt preview, a theme picked from the list (its
# prompt.* lines written to shell.conf, every other line of the file kept),
# the person's own theme saved as a file, and the prompt's colors changed by
# a swatch. The page never writes ~/.zshrc or ~/.bashrc.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HOME/.cache/vergence-headless/home
    conf=$home/.config/vergence/shell.conf
    themes=$home/.config/vergence/shell-themes
    # The profile is shared: whatever was there goes back at the end.
    kept=$(cat "$conf" 2>/dev/null); had=$([ -e "$conf" ] && echo 1)
    zshrc_before=$(cat "$home/.zshrc" 2>/dev/null)
    rm -rf "$themes"
    mkdir -p "$(dirname "$conf")"
    printf '# my own notes\nalias.rm = rm -I\nnot a setting at all\n' > "$conf"
    w_of() { vctl windows | grep '"vergence-settings"' | head -1 | cut -d' ' -f1; }
    node() { vctl find "* > $1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'; }
    vctl spawn "$TARGET/vergence-settings --page shell" >/dev/null
    i=0; while [ -z "$(w_of)" ]; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    w=$(w_of)
    vctl tree > "$OUT/tree-start.txt"
    check "$(yes_if "grep -q 'Prompt preview' '$OUT/tree-start.txt' && grep -q 'Login shell' '$OUT/tree-start.txt'")" "the page: preview, themes, login shell"
    shot MEM-1 start >/dev/null

    # A built-in theme: Classic.
    vctl act "$w" "$(node 'choice:Prompt theme')" choose Classic >/dev/null; sleep 1.2
    check "$(yes_if "grep -qx 'prompt.layout=classic' '$conf' && grep -qx 'prompt.blank_line=no' '$conf'")" "Classic: its lines in shell.conf"
    check "$(yes_if "[ \"\$(head -3 '$conf')\" = \"\$(printf '# my own notes\nalias.rm = rm -I\nnot a setting at all')\" ]")" "the person's lines kept, in place"
    shot MEM-1 classic >/dev/null

    # A color of one's own, then saved as a theme.
    vctl act "$w" "$(node 'button:Folder: bright cyan')" press >/dev/null; sleep 1
    check "$(yes_if "grep -qx 'prompt.dir_color=14' '$conf'")" "a swatch: prompt.dir_color=14"
    vctl act "$w" "$(node "text field:New theme's name")" set "Cyan path" >/dev/null; sleep 0.5
    vctl act "$w" "$(node 'button:Save the theme')" press >/dev/null; sleep 1
    check "$(yes_if "grep -qx 'prompt.dir_color=14' '$themes/Cyan path.conf'")" "saved as a theme file"
    vctl tree > "$OUT/tree-saved.txt"
    check "$(yes_if "grep -q 'Delete the theme Cyan path' '$OUT/tree-saved.txt'")" "the saved theme is listed, deletable"

    # Back to Vergence's: every prompt line goes, the person's stay.
    vctl act "$w" "$(node 'choice:Prompt theme')" choose Vergence >/dev/null; sleep 1.2
    check "$(yes_if "! grep -q '^prompt\.' '$conf' && grep -q 'alias.rm = rm -I' '$conf'")" "Vergence's theme: no prompt lines, the rest kept"
    check "$(yes_if "[ \"\$(cat '$home/.zshrc' 2>/dev/null)\" = '$zshrc_before' ]")" "~/.zshrc untouched"
    # Deleted without applying it first, after asking.
    vctl act "$w" "$(node 'button:Delete the theme Cyan path')" press >/dev/null; sleep 1
    check "$(yes_if "[ -f '$themes/Cyan path.conf' ]")" "Delete asks first"
    vctl act "$w" "$(node 'button:Delete')" press >/dev/null; sleep 1
    check "$(yes_if "[ ! -e '$themes/Cyan path.conf' ] && ! grep -q '^prompt\.' '$conf'")" "deleted; the prompt as it was"
    shot MEM-1 vergence >/dev/null
    vctl act "$w" "$(node 'button:Add the alias')" reveal >/dev/null; sleep 1.5
    shot MEM-1 lower >/dev/null

    # Fewer commands kept asks first, beside the setting; more does not.
    vctl act "$w" "$(node 'choice:Commands kept')" choose 500 >/dev/null; sleep 1
    vctl tree > "$OUT/tree-history.txt"
    check "$(yes_if "! grep -q '^history.size' '$conf' && grep -q 'button \"Keep fewer\"' '$OUT/tree-history.txt'")" "fewer commands: asked first, nothing changed yet"
    vctl act "$w" "$(node 'choice:Commands kept')" reveal >/dev/null; sleep 1
    shot MEM-1 history-ask >/dev/null
    vctl act "$w" "$(node 'button:Keep fewer')" press >/dev/null; sleep 1
    check "$(yes_if "grep -qx 'history.size=500' '$conf'")" "Keep fewer: history.size=500"
    vctl act "$w" "$(node 'choice:Commands kept')" choose 10,000 >/dev/null; sleep 1
    check "$(yes_if "! grep -q '^history.size' '$conf'")" "more again, the default: no line, no question"

    # The setup not loaded (the profile's ~/.zshrc is its own): Start
    # Fresh keeps the file under another name, after asking. Only where the
    # login shell is zsh and the setup is installed, as the page offers it.
    if grep -q 'button "Start fresh"' "$OUT/tree-start.txt" && [ "$(getent passwd "$(id -un)" | cut -d: -f7 | sed 's#.*/##')" = zsh ]; then
        printf '# the tests own zshrc\n' > "$home/.zshrc"
        vctl act "$w" "$(node 'button:Start fresh')" press >/dev/null; sleep 1
        vctl act "$w" "$(node 'button:Start Fresh')" press >/dev/null; sleep 1
        check "$(yes_if "grep -q '^source .*/share/vergence/zshrc' '$home/.zshrc' && [ \"\$(cat '$home/.zshrc.pre-vergence')\" = '# the tests own zshrc' ]")" "Start Fresh: the old ~/.zshrc kept as .zshrc.pre-vergence, a new one loads the setup"
        rm -f "$home/.zshrc.pre-vergence"
        printf '%s\n' "$zshrc_before" > "$home/.zshrc"
    fi

    # The person's own lines below the setup's win: those settings show as
    # theirs, with the line, and no control (nothing in the file changes).
    # (The page reads the login shell's own file: zsh's here.)
    if [ -f /usr/share/vergence/zshrc ] && [ "$(getent passwd "$(id -un)" | cut -d: -f7 | sed 's#.*/##')" = zsh ]; then
        printf 'source /usr/share/vergence/zshrc\nalias rm='"'"'rm -I'"'"'\nalias mkdir='"'"'mkdir -pv'"'"'\nbindkey -A viins main\nfortune | cowsay\n' > "$home/.zshrc"
        before=$(cat "$home/.zshrc")
        kill "$(vctl windows | grep '"vergence-settings"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')" 2>/dev/null; sleep 1
        vctl spawn "$TARGET/vergence-settings --page shell" >/dev/null
        i=0; while [ -z "$(w_of)" ]; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 2
        w=$(w_of)
        vctl tree > "$OUT/tree-rc.txt"
        check "$(yes_if "grep -q 'sets 4 of these settings itself' '$OUT/tree-rc.txt'")" "your ~/.zshrc: 4 settings counted (rm, mkdir, keys, fortune)"
        check "$(yes_if "grep -q 'Set by line 4 of your ~/.zshrc: bindkey -A viins main' '$OUT/tree-rc.txt' && ! grep -q 'choice \"Editing keys\"' '$OUT/tree-rc.txt'")" "Editing keys: the line shown, no control"
        check "$(yes_if "grep -q 'Set by line 3 of your ~/.zshrc' '$OUT/tree-rc.txt'")" "mkdir, theirs alone, listed"
        check "$(yes_if "[ \"\$(cat '$home/.zshrc')\" = \"\$before\" ]")" "their ~/.zshrc unchanged"
        shot MEM-1 rc >/dev/null
        printf '%s\n' "$zshrc_before" > "$home/.zshrc"
    fi

    # After a login shell change: a dialog offers Log Out…, which opens the
    # desktop's own Log Out dialog (bus v60); the session is not ended here.
    vctl spawn "$TARGET/vergence-settings --login-shell-dialog bash" >/dev/null
    i=0; while ! vctl windows | grep -q '"Login shell changed"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 40 ] && break; done
    sleep 1
    check "$(yes_if "vctl windows | grep -q '\"Login shell changed\"'")" "the login shell dialog opens"
    shot MEM-1 login-shell-dialog >/dev/null
    d=$(vctl windows | grep '"Login shell changed"' | head -1 | cut -d' ' -f1)
    vctl act "$d" "$(node 'button:Log Out')" press >/dev/null; sleep 1.5
    check "$(yes_if "grep -q 'the log out dialog, asked for by client' '$HOME/.cache/vergence-headless/server.log'")" "Log Out…: the desktop's Log Out dialog opens"
    check "$(yes_if "! vctl windows | grep -q '\"Login shell changed\"'")" "the login shell dialog closes"
    shot MEM-1 log-out-dialog >/dev/null
    vctl key Escape >/dev/null; sleep 0.5

    kill "$(vctl windows | grep '"vergence-settings"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')" 2>/dev/null
    rm -rf "$themes"
    if [ -n "$had" ]; then printf '%s\n' "$kept" > "$conf"; else rm -f "$conf"; fi
}
