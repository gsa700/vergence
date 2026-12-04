# A ~/.bashrc that only loads the setup (setup: run.sh): defaults, Terminal's codes, every shell.conf change followed, bad lines ignored.
fail=0; ck() { if [[ "$2" == "$3" ]]; then echo "  ok   $1"; else echo "  FAIL $1: got [$2] want [$3]"; fail=1; fi; }
reload() { printf "%s\n" "$1" > $HOME/.config/vergence/shell.conf; _vg_prompt_command >/dev/null; }
km() { [[ -o vi ]] && echo vi || echo emacs; }
ck "plain defaults" "$HISTSIZE/$HISTFILESIZE $EDITOR $(km) ${BASH_ALIASES[df]} ${BASH_ALIASES[..]}" "50000/50000 nano emacs df -h cd .."
ck "prompt text" "$(p=${PS1@P}; p=${p//[^[:print:]]/}; echo "${p##*133;B}" | sed 's/\[[0-9;]*m//g')" ""
ck "histappend on" "$(shopt -q histappend && echo on)" on
cd "$HOME/two words/é"; _vg_prompt_command > $HOME/out.txt
ck "OSC 7 encodes bytes" "$(grep -ac 'two%20words/%C3%A9' $HOME/out.txt)" 1
ck "title uses ~" "$(grep -ac '2;~/two words/é' $HOME/out.txt)" 1
reload $'keys.mode=vi\nalias.ls=ls -l\nalias.df=\neditor.terminal=vi\nhistory.size=1234\nprompt.blank_line=no\nprompt.user_color=cyan\nprompt.host_color=}evil\nalias.bad name=x\nnot a line\n  # comment\n unknown.key = 1'
ck "all follow" "$HISTSIZE/$HISTFILESIZE $EDITOR $(km) ${BASH_ALIASES[ls]} ${BASH_ALIASES[df]+set}" "1234/1234 vi vi ls -l "
ck "color name, bad color falls back" "$([[ $PS1 == *'[36m\]\u'*'[95m\]\h'* ]] && echo y)" y
ck "no blank line" "$([[ $PS1 != *'\n'* ]] && echo y)" y
rm $HOME/.config/vergence/shell.conf; _vg_prompt_command >/dev/null
ck "conf removed: defaults back" "$HISTSIZE $EDITOR $(km) ${BASH_ALIASES[ls]} ${BASH_ALIASES[df]}" "50000 nano emacs ls --color=auto df -h"
set -u; _vg_prompt_command >/dev/null; x=${PS0@P}; reload 'alias.df='; ck "works under set -u" "${BASH_ALIASES[df]+set}" ""
exit $fail
