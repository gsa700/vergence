#!/bin/sh
# Test what tools/install.sh does on a machine that has Vergence's packages:
# it refuses to install over them, and --uninstall leaves the packaged vdm its
# PAM files (without them nobody logs in there or unlocks a screen).
#
#   sh tools/install-tests.sh
#
# Each case runs in a sandbox (bubblewrap) with an /etc and a /var of its own,
# the system's programs read-only, no root, and a stand-in for xbps-query that
# knows the packages the case names. Nothing on the machine is touched.
# Skipped without bwrap.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
command -v bwrap >/dev/null 2>&1 || { echo "install tests: skipped (no bwrap)"; exit 0; }
tmp=$(mktemp -d "${TMPDIR:-/tmp}/vergence-install-tests.XXXXXX") || exit 1
trap 'rm -rf "$tmp"' EXIT INT TERM
fails=0

# A build with every program install.sh asks for, none of them real.
mkdir -p "$tmp/release" "$tmp/stubs"
for p in $(sed -n 's/^programs="\(.*\)"$/\1/p' "$ROOT/tools/install.sh") vdm; do
    printf '#!/bin/sh\nexit 0\n' > "$tmp/release/$p"
    chmod 755 "$tmp/release/$p"
done
# xbps-query NAME, as install.sh asks it.
cat > "$tmp/stubs/xbps-query" <<'EOF'
#!/bin/sh
for p in $INSTALLED; do [ "$p" = "$1" ] && exit 0; done
exit 2
EOF
chmod 755 "$tmp/stubs/xbps-query"

# An /etc and a /var that an install from a checkout wrote.
machine() {
    rm -rf "$tmp/etc" "$tmp/var"
    mkdir -p "$tmp/etc/pam.d" "$tmp/etc/sv/vdm" "$tmp/var/lib/vdm"
    for f in vdm vdm-unlock vdm-greeter vdm-autologin vdm-elevate; do
        echo "# written by tools/install.sh" > "$tmp/etc/pam.d/$f"
    done
    printf '#!/bin/sh\nexec /opt/vergence/sbin/vdm\n' > "$tmp/etc/sv/vdm/run"
    touch "$tmp/var/lib/vdm/login-screen"
}

# installer "PACKAGES" ARGS...: install.sh in the sandbox, what it said in $out.
installer() {
    packages=$1; shift
    set -- --unshare-all --die-with-parent --ro-bind /usr /usr --proc /proc --dev /dev --tmpfs /tmp \
        --bind "$tmp/etc" /etc --bind "$tmp/var" /var --ro-bind "$ROOT/tools" /src/tools \
        --ro-bind "$tmp/release" /release --ro-bind "$tmp/stubs" /stubs \
        --clearenv --setenv PATH /stubs:/usr/bin:/bin --setenv INSTALLED "$packages" --setenv VERGENCE_RELEASE_DIR /release \
        /bin/sh /src/tools/install.sh --prefix /opt/vergence "$@"
    for d in bin sbin lib lib32 lib64; do
        if [ -L "/$d" ]; then set -- --symlink "$(readlink "/$d")" "/$d" "$@"
        elif [ -d "/$d" ]; then set -- --ro-bind "/$d" "/$d" "$@"; fi
    done
    out=$(bwrap "$@" 2>&1)
}

check() {
    if eval "$2"; then echo "ok    $1"; else echo "FAIL  $1"; echo "$out" | sed 's/^/        /'; fails=$((fails + 1)); fi
}

for packages in vergence-core "vergence-core vergence-term" "vergence vergence-core" vergence; do
    case $packages in *vergence-core*) owner=vergence-core ;; *) owner=vergence ;; esac
    machine
    installer "$packages" --browser
    check "[$packages] an install is refused" 'case $out in *"installed here"*) true ;; *) false ;; esac'
    installer "$packages" --uninstall
    check "[$packages] --uninstall ran" 'case $out in *"removed Vergence from"*) true ;; *) false ;; esac'
    check "[$packages] --uninstall leaves the PAM files" '[ "$(ls "$tmp/etc/pam.d" | wc -l)" -eq 5 ]'
    check "[$packages] --uninstall leaves the login screen setting" '[ -e "$tmp/var/lib/vdm/login-screen" ]'
    # Twice -f: once keeps the configuration files, which the PAM files and the sleep hook are.
    check "[$packages] --uninstall says how to get the package's files back" 'case $out in *"xbps-install -ff $owner "*) true ;; *) false ;; esac'
    check "[$packages] --uninstall says that resets the configuration" 'case $out in *"configuration files"*reset*) true ;; *) false ;; esac'
done
machine
installer "" --browser
check "[no package] an install goes on, to ask for root" 'case $out in *"needs root"*) true ;; *) false ;; esac'
installer "" --uninstall
check "[no package] --uninstall removes the PAM files" '[ "$(ls "$tmp/etc/pam.d" | wc -l)" -eq 0 ]'
check "[no package] --uninstall removes the service" '[ ! -e "$tmp/etc/sv/vdm/run" ]'
check "[no package] --uninstall removes the login screen setting" '[ ! -e "$tmp/var/lib/vdm/login-screen" ]'

[ "$fails" -eq 0 ] && echo "install tests: all passed" || echo "install tests: $fails failed"
[ "$fails" -eq 0 ]
