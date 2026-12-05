# Inside Terminal (setup: run.sh): the line and cursor reported for its suggestions, encoded; their plugins named; the hooks beside theirs.
fail=0; ck() { if [[ "$2" == "$3" ]]; then echo "  ok   $1"; else echo "  FAIL $1: got [$2] want [$3]"; fail=1; fi; }
BUFFER=$'ls --co; echo 50%\tx' CURSOR=7
ck "line and cursor, encoded" "$(_vg_line_report)" $'\e]6973;L;7;ls --co%3B echo 50%25%09x\a'
BUFFER='héllo' CURSOR=5
ck "letters beyond ASCII as they are" "$(_vg_line_report)" $'\e]6973;L;5;héllo\a'
ck "done" "$(_vg_line_done)" $'\e]6973;E\a'
_vg_urlencode "/tmp/two words/é"
ck "OSC 7's folder encoded a byte at a time" "$REPLY" "/tmp/two%20words/%C3%A9"
ck "their plugin named" "$(_vg_plugins_report)" $'\e]6973;P;zsh-autosuggestions\a'
ck "hooked beside other widgets" "$(zstyle -L zle-hook types >/dev/null; print -r -- ${(M)${(f)"$(zstyle -L ':add-zle-hook-widget:*')"}:#*_vg_line_report*} | wc -l | tr -d ' ')" 1
print -r -- 'terminal.integration=no' > $HOME/.config/vergence/shell.conf; _vg_conf_mtime=-1; _vg_precmd >/dev/null
ck "integration off: nothing sent" "$(_vg_line_report; _vg_plugins_report)" ""
exit $fail
