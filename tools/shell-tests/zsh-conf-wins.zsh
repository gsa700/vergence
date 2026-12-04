# shell.conf names an alias, VISUAL and the history file the person's ~/.zshrc also sets above the loading line (setup: run.sh): shell.conf wins at startup.
fail=0; ck() { if [[ "$2" == "$3" ]]; then echo "  ok   $1"; else echo "  FAIL $1: got [$2] want [$3]"; fail=1; fi; }
ck "explicit alias wins at startup" "${aliases[df]}" "df -m"
ck "explicit VISUAL wins at startup" "$VISUAL" cat
ck "explicit history.file wins" "$HISTFILE" "$HOME/.conf-hist"
ck "default size does not lower theirs" "$HISTSIZE/$SAVEHIST" "900000/900000"
exit $fail
