# The shell setups (data/shell/zshrc, data/shell/bashrc) in shells of their
# own: each case gets a throwaway HOME holding the ~/.zshrc or ~/.bashrc and
# shell.conf it needs, then runs as `zsh -ic` / `bash -ic` with nothing of
# the caller's environment. The rule they check: nothing of the person's is
# taken away (their aliases, keys, editor, prompt, history and its file stay
# through startup and live reload); only a line in shell.conf is a choice.
#
#   sh tools/shell-tests/run.sh [case...]     cases: the file names here
#
# A shell that is not installed skips its cases. GNU ls is assumed (the ls
# alias default); nano and vi are stand-ins on PATH, as the setups set
# EDITOR only to a program that exists.
set -u
here=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$here/../.." && pwd)
tmp=$(mktemp -d "${TMPDIR:-/tmp}/vergence-shell-tests.XXXXXX") || exit 1
trap 'rm -rf "$tmp"' EXIT INT TERM

mkdir -p "$tmp/bin"
for p in nano vi; do printf '#!/bin/sh\nexit 0\n' > "$tmp/bin/$p"; chmod +x "$tmp/bin/$p"; done

zsrc="source $ROOT/data/shell/zshrc"
bsrc="source $ROOT/data/shell/bashrc"

# setup CASE HOME: the files the case starts from.
setup() {
    h=$2
    mkdir -p "$h/.config/vergence"
    case $1 in
    zsh-theirs-stay)
        # Theirs above the loading line, and below it (the usual place).
        cat > "$h/.zshrc" <<EOF
alias df='df -k'
export VISUAL=myvisual
HISTFILE=\$HOME/.my-zsh-history
HISTSIZE=900000 SAVEHIST=900000
$zsrc
alias ls='ls -AFGhl --color'
setopt SHARE_HISTORY
bindkey -v
export EDITOR=vi
EOF
        ;;
    zsh-conf-wins)
        cat > "$h/.zshrc" <<EOF
alias df='df -k'
export VISUAL=myvisual
HISTFILE=\$HOME/.my-zsh-history
HISTSIZE=900000 SAVEHIST=900000
$zsrc
EOF
        printf '%s\n' 'alias.df = df -m' 'editor.visual = cat' 'history.file = ~/.conf-hist' \
            > "$h/.config/vergence/shell.conf"
        ;;
    zsh-plain)
        printf '%s\n' "$zsrc" > "$h/.zshrc"
        ;;
    zsh-line-report)
        # Inside Terminal (its TERM_PROGRAM), with a suggestion plugin of theirs loaded.
        printf '%s\n' 'export TERM_PROGRAM=vergence-term' '_zsh_autosuggest_start() { :; }' "$zsrc" > "$h/.zshrc"
        ;;
    bash-theirs-stay)
        # A long, unlimited history, and the loading line at the end.
        seq 1 80000 | sed 's/^/echo /' > "$h/.bash_history"
        cat > "$h/.bashrc" <<EOF
HISTSIZE=-1
HISTFILESIZE=-1
alias df='df -k'
alias rm='rm -I'
export EDITOR=vi
set -o vi
HISTCONTROL=ignorespace
PROMPT_COMMAND='theirpc=ran'
PS0=theirs0
$bsrc
EOF
        ;;
    bash-plain)
        printf '%s\n' "$bsrc" > "$h/.bashrc"
        mkdir -p "$h/two words/é"
        ;;
    *) return 1 ;;
    esac
}

if [ $# -eq 0 ]; then
    set -- $(cd "$here" && ls *.zsh *.sh | grep -v '^run\.sh$' | sed 's/\.[a-z]*$//')
fi
fail=0
for c in "$@"; do
    c=${c%.zsh}; c=${c%.sh}
    case $c in zsh-*) sh=zsh f=$here/$c.zsh ;; bash-*) sh=bash f=$here/$c.sh ;; *) sh= f= ;; esac
    if [ -z "$f" ] || [ ! -f "$f" ]; then echo "FAIL $c: no such case"; fail=1; continue; fi
    if ! command -v "$sh" >/dev/null 2>&1; then echo "skip $c: no $sh here"; continue; fi
    h=$tmp/home-$c
    mkdir -p "$h"
    setup "$c" "$h"
    echo "== $c"
    env -i HOME="$h" TERM=xterm PATH="$tmp/bin:$PATH" "$sh" -ic "source '$f'" </dev/null 2>"$tmp/$c.err"
    rc=$?
    if [ $rc -ne 0 ]; then
        fail=1; echo "FAIL $c (status $rc)"; sed 's/^/  stderr: /' "$tmp/$c.err" | head -10
    fi
done
[ $fail -eq 0 ] && echo "shell tests PASSED" || echo "shell tests FAILED"
exit $fail
