# A ~/.bashrc that only loads the setup (setup: run.sh): defaults, Terminal's codes, every shell.conf change followed, bad lines ignored.
fail=0; ck() { if [[ "$2" == "$3" ]]; then echo "  ok   $1"; else echo "  FAIL $1: got [$2] want [$3]"; fail=1; fi; }
reload() { printf "%s\n" "$1" > $HOME/.config/vergence/shell.conf; _vg_prompt_command >/dev/null; }
km() { [[ -o vi ]] && echo vi || echo emacs; }
ck "plain defaults" "$HISTSIZE/$HISTFILESIZE $EDITOR $(km) ${BASH_ALIASES[df]} ${BASH_ALIASES[..]}" "10000/10000 nano emacs df -h cd .."
ck "prompt text" "$(p=${PS1@P}; p=${p//[^[:print:]]/}; echo "${p##*133;B}" | sed 's/\[[0-9;]*m//g')" ""
ck "histappend on" "$(shopt -q histappend && echo on)" on
cd "$HOME/two words/é"; _vg_prompt_command > $HOME/out.txt
ck "OSC 7 encodes bytes" "$(grep -ac 'two%20words/%C3%A9' $HOME/out.txt)" 1
ck "title uses ~" "$(grep -ac '2;~/two words/é' $HOME/out.txt)" 1
reload $'keys.mode=vi\nalias.ls=ls -l\nalias.df=\neditor.terminal=vi\nhistory.size=1234\nprompt.blank_line=no\nprompt.user_color=cyan\nprompt.host_color=}evil\nalias.bad name=x\nnot a line\n  # comment\n unknown.key = 1'
ck "all follow" "$HISTSIZE/$HISTFILESIZE $EDITOR $(km) ${BASH_ALIASES[ls]} ${BASH_ALIASES[df]+set}" "1234/1234 vi vi ls -l "
ck "color name, bad color falls back" "$([[ $PS1 == *'[36m\]\u'*'[95m\]\h'* ]] && echo y)" y
ck "no blank line" "$([[ $PS1 != *'\n'* ]] && echo y)" y
strip() { local p=${1@P}; p=${p//$'\e]133;'[AB]$'\a'/}; printf '%s' "$p" | tr -d '\001\002' | sed $'s/\e\\[[0-9;]*m//g'; }
cd ~
reload $'prompt.layout=classic\nprompt.blank_line=no\nprompt.user_color=default'
ck "classic layout" "$(strip "$PS1")" "$(id -un)@${HOSTNAME%%.*}:~\$ "
ck "default color: the terminal's own" "$([[ $PS1 == *'[39m\]\u'* ]] && echo y)" y
reload $'prompt.layout=nonsense'
ck "unknown layout: vergence's" "$(strip "$PS1")" $'\r\n'"$(id -un) @ ${HOSTNAME%%.*} : ~ : "
# The welcome: one empty line before the first prompt, the prompt's own or its.
printf 'welcome.date=yes\n' > $HOME/.config/vergence/shell.conf
out="$(bash -ic exit </dev/null 2>/dev/null; printf X)"
ck "welcome, then the prompt's blank line: no empty line of its own" "$([[ ${out: -3:1} != $'\n' && ${out: -2} == $'\nX' ]] && echo y)" y
printf 'welcome.date=yes\nprompt.blank_line=no\n' > $HOME/.config/vergence/shell.conf
out="$(bash -ic exit </dev/null 2>/dev/null; printf X)"
ck "welcome without the prompt's blank line: one of its own" "$([[ ${out: -4:1} != $'\n' && ${out: -3} == $'\n\nX' ]] && echo y)" y
rm $HOME/.config/vergence/shell.conf; _vg_prompt_command >/dev/null
ck "conf removed: defaults back" "$HISTSIZE $EDITOR $(km) ${BASH_ALIASES[ls]} ${BASH_ALIASES[df]}" "10000 nano emacs ls --color=auto df -h"
set -u; _vg_prompt_command >/dev/null; x=${PS0@P}; reload 'alias.df='; ck "works under set -u" "${BASH_ALIASES[df]+set}" ""
exit $fail
