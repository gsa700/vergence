# A ~/.zshrc that only loads the setup (setup: run.sh): defaults, every shell.conf change followed on reload, and back.
fail=0; ck() { if [[ "$2" == "$3" ]]; then echo "  ok   $1"; else echo "  FAIL $1: got [$2] want [$3]"; fail=1; fi; }
km() { print -r -- ${${(z)"$(bindkey -lL main)"}[3]} }
reload() { print -r -- "$1" > $HOME/.config/vergence/shell.conf; _vg_conf_mtime=-1; _vg_precmd >/dev/null }
ck "plain: defaults" "$HISTSIZE/$SAVEHIST $HISTFILE $EDITOR $(km) ${aliases[df]}" "50000/50000 $HOME/.zsh_history nano emacs df -h"
reload $'keys.mode=vi\nalias.ls=ls -l\nalias.df=\neditor.terminal=vi\nhistory.size=7'
ck "plain: all follow" "$HISTSIZE $EDITOR $(km) ${aliases[ls]} ${+aliases[df]}" "7 vi viins ls -l 0"
strip() { print -rP -- "$1" | sed $'s/\e\\[[0-9;]*m//g; s/\e\\][^\a]*\a//g' }
cd ~
reload $'prompt.layout=classic\nprompt.blank_line=no\nprompt.user_color=default'
ck "classic layout" "$(strip "$PROMPT")" "$(id -un)@${HOST%%.*}:~\$ "
ck "default color: the terminal's own" "$([[ $PROMPT == *'%f%n%F{15}@'* ]] && print y)" y
reload $'prompt.layout=nonsense\nprompt.dir_color=}evil'
ck "unknown layout: vergence's" "$(strip "$PROMPT")" $'\n'"$(id -un) @ ${HOST%%.*} : ~ : "
ck "bad color falls back" "$([[ $PROMPT == *'%F{2}%~'* ]] && print y)" y
reload ''
ck "plain: defaults back" "$HISTSIZE $EDITOR $(km) ${aliases[ls]} ${aliases[df]}" "50000 nano emacs ls --color=auto df -h"
source ~/.zshrc
reload $'alias.df='
ck "after re-source: still managed" "${+aliases[df]}" 0
exit $fail
