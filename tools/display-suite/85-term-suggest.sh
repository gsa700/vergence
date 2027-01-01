# Terminal's suggestions as you type (suggest.rs) with Vergence's zsh setup
# (its line report): typing an option shows the command's options read from
# its man page, Alt+Enter takes the chosen one and the shell's line has it;
# an option whose argument is a signal offers signal names; Esc hides the
# list until the next word. The popup is a list in the meaning tree.
scenario() {
    zsh=$(command -v zsh) || { echo "  ok   skipped: no zsh on this machine"; return 0; }
    command -v ls >/dev/null && [ -n "$(man -w ls 2>/dev/null)" ] || { echo "  ok   skipped: no ls man page"; return 0; }
    headless "1920x1080 531x299@60" || return 1
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    printf '\n[terminal]\nblink = false\n' >> "$cfg"
    printf 'source %s/data/shell/zshrc\n' "$ROOT" > "$home/.zshrc"
    rm -rf "$home/.cache/vergence/options"
    vctl spawn "env SHELL=$zsh $TARGET/vergence-term" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    t=$(vctl windows | grep '"vergence-term"' | head -1 | cut -d' ' -f1)
    vctl focus "$t" >/dev/null
    sleep 0.5
    tree() { vctl tree "$t"; }

    # ls's options, from its man page: --color among them.
    vctl type "ls --co" >/dev/null; sleep 1.5
    tree > "$OUT/tree-ls.txt"
    check "$(yes_if "grep -q 'list \"suggestions\"' '$OUT/tree-ls.txt'")" "typing an option shows the suggestions"
    check "$(yes_if "grep -q 'listitem \"--color' '$OUT/tree-ls.txt'")" "--color among them, from ls's man page"
    rm -f "$SHOTS/window-$t.png"; vctl picture "$t" >/dev/null; sleep 1.5
    cp "$SHOTS/window-$t.png" "$OUT/popup.png" 2>/dev/null
    # Alt+Enter takes the chosen one: the shell's line has it.
    vctl key alt+Return >/dev/null; sleep 0.8
    tree > "$OUT/tree-taken.txt"
    # The line as typed, its wraps joined: the prompt names the folder, and
    # from a long one (a worktree's) "ls --color" wraps at the window's edge
    # and reads "ls --co\nlor", or "ls\n--color" with the space gone.
    taken=$(sed 's/\\n//g' "$OUT/tree-taken.txt")
    check "$(yes_if 'printf "%s\n" "$taken" | grep -q "ls *--colo" && ! printf "%s\n" "$taken" | grep -q "list \"suggestions\""')" "Alt+Enter takes it into the shell's line; the list goes"
    vctl key ctrl+u >/dev/null; sleep 0.3

    # A subcommand's options are its own: git commit's from git-commit(1).
    if command -v git >/dev/null && [ -n "$(man -w git-commit 2>/dev/null)" ]; then
        vctl type "git commit --am" >/dev/null; sleep 1.5
        check "$(yes_if "vctl tree '$t' | grep -q 'listitem \"--amend'")" "git commit --am offers --amend (a subcommand's own page)"
        vctl key ctrl+u >/dev/null; sleep 0.3
    fi

    # kill -s: its argument is a signal, so signal names are offered.
    vctl type "kill -s" >/dev/null; vctl key space >/dev/null; sleep 1.5
    tree > "$OUT/tree-kill.txt"
    check "$(yes_if "grep -q 'listitem \"TERM\"' '$OUT/tree-kill.txt'")" "after kill -s, signal names"
    # Esc hides the list for this word.
    vctl key Escape >/dev/null; sleep 0.5
    check "$(yes_if "! vctl tree '$t' | grep -q 'list \"suggestions\"'")" "Esc hides it"
    # Esc then a key is Alt with it in zsh's emacs keys: Ctrl+C lets the line go.
    vctl key ctrl+c >/dev/null; sleep 0.3

    : > "$home/.zshrc"
    printf '%s\n' "$kept" > "$cfg"
}
