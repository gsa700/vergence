# A ~/.zshrc with the person's settings above and below the loading line (setup: run.sh): startup and reload leave them, shell.conf lines apply.
fail=0; ck() { if [[ "$2" == "$3" ]]; then echo "  ok   $1"; else echo "  FAIL $1: got [$2] want [$3]"; fail=1; fi; }
km() { print -r -- ${${(z)"$(bindkey -lL main)"}[3]} }
reload() { print -r -- "$1" > $HOME/.config/vergence/shell.conf; _vg_conf_mtime=-1; _vg_precmd >/dev/null }
ck "alias above the line kept (default)" "${aliases[df]}" "df -k"
ck "VISUAL above the line kept (default)" "$VISUAL" myvisual
ck "HISTFILE above the line kept" "$HISTFILE" "$HOME/.my-zsh-history"
ck "ls below kept" "${aliases[ls]}" "ls -AFGhl --color"
ck "grep default" "${aliases[grep]}" "grep --color=auto"
reload $'prompt.dir_color=4\nalias.ll=ls -l\nkeys.mode=emacs\neditor.terminal=cat'
ck "reload: big history not shrunk" "$HISTSIZE/$SAVEHIST" "900000/900000"
ck "reload: their SHARE_HISTORY stays" "$([[ -o sharehistory ]] && print on)" on
ck "reload: keys stay vi" "$(km)" viins
ck "reload: EDITOR theirs" "$EDITOR" vi
ck "reload: ls theirs" "${aliases[ls]}" "ls -AFGhl --color"
ck "reload: ll added" "${aliases[ll]}" "ls -l"
ck "reload: prompt follows" "$([[ $PROMPT == *'%F{4}%~'* ]] && print y)" y
reload $'history.size=1000\nhistory.share=no'
ck "explicit size applies" "$HISTSIZE/$SAVEHIST" "1000/1000"
ck "explicit share=no... unchanged value, their setopt stays" "$([[ -o sharehistory ]] && print on)" on
reload $'history.share=yes'
reload $'history.share=no'
ck "share changed in conf applies" "$([[ -o sharehistory ]] && print on || print off)" off
exit $fail
