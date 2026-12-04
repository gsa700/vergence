# A ~/.bashrc with the person's settings and an 80000-line unlimited history, the loading line at its end (setup: run.sh): all of it stays.
fail=0; ck() { if [[ "$2" == "$3" ]]; then echo "  ok   $1"; else echo "  FAIL $1: got [$2] want [$3]"; fail=1; fi; }
reload() { printf "%s\n" "$1" > $HOME/.config/vergence/shell.conf; _vg_prompt_command >/dev/null; }
km() { [[ -o vi ]] && echo vi || echo emacs; }
ck "history file untouched at startup" "$(wc -l < ~/.bash_history)" 80000
ck "unlimited history kept" "$HISTSIZE/$HISTFILESIZE" "-1/-1"
ck "their alias df kept" "${BASH_ALIASES[df]}" "df -k"
ck "their rm kept" "${BASH_ALIASES[rm]}" "rm -I"
ck "grep default added" "${BASH_ALIASES[grep]}" "grep --color=auto"
ck "their EDITOR kept" "$EDITOR" vi
ck "their vi keys kept" "$(km)" vi
ck "HISTCONTROL: theirs plus ours" "$HISTCONTROL" "ignorespace:ignoredups:erasedups"
ck "PROMPT_COMMAND: ours first, theirs kept" "$PROMPT_COMMAND" "_vg_prompt_command; theirpc=ran"
ck "PS0: ours then theirs" "$([[ $PS0 == *'133;C'*theirs0 ]] && echo y)" y
ck "HISTFILE bash's own" "${HISTFILE}" "$HOME/.bash_history"
ck "prompt is Vergence's (line at the end)" "$([[ $PS1 == *'\u '*'\w'* && $PS1 == *'133;A'* ]] && echo y)" y
x=${PS0@P}; ck "PS0 notes a command ran" "$_vg_ran_command" 1
(exit 3); _vg_prompt_command > $HOME/out.txt; ck "exit code handed on" "$?" 3
ck "OSC 133 D with the code" "$(grep -ac $'133;D;3' $HOME/out.txt)" 1
ck "OSC 7 folder" "$(grep -ac "7;file://$HOSTNAME$PWD" $HOME/out.txt)" 1
reload $'prompt.dir_color=4\nkeys.mode=emacs\nalias.df=df -m\nalias.ll=ls -l\neditor.terminal=cat\nhistory.ignore_dups=no'
ck "reload: prompt follows" "$([[ $PS1 == *'[34m\]\w'* ]] && echo y)" y
ck "reload: their vi keys stay (the line names the default they never used)" "$(km)" vi
ck "reload: their df stays" "${BASH_ALIASES[df]}" "df -k"
ck "reload: ll added" "${BASH_ALIASES[ll]}" "ls -l"
ck "reload: their EDITOR stays" "$EDITOR" vi
ck "reload: only our words leave HISTCONTROL" "$HISTCONTROL" "ignorespace"
ck "reload: history still unlimited" "$HISTSIZE/$HISTFILESIZE" "-1/-1"
PS1='mine> '; alias ll='ls -la'; set -o vi
reload $'prompt.dir_color=5\nalias.ll=ls -lh\nkeys.mode=vi\nterminal.integration=no'
ck "hand prompt kept" "$PS1" "mine> "
ck "hand alias kept" "${BASH_ALIASES[ll]}" "ls -la"
ck "integration off: PS0 back to theirs" "$PS0" theirs0
ck "history file never cut" "$(wc -l < ~/.bash_history)" 80000
exit $fail
