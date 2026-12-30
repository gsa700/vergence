# What is left of a shown password in the memory of the window and the server: once
# it is hidden, after a lock, and after the window closed. It is looked for as text
# and as a scene has it: the glyphs' numbers, whichever the font has, since equal
# letters have equal ones. While it is shown both have to be found.
scenario() {
    command -v cc >/dev/null || { check 1 "no C compiler: not looked"; return; }
    # Another process may read these only where they say so.
    cat >"$OUT/let.c" <<'E'
#include <sys/prctl.h>
__attribute__((constructor)) static void let(void) { prctl(PR_SET_PTRACER, PR_SET_PTRACER_ANY, 0, 0, 0); }
E
    cat >"$OUT/left.c" <<'E'
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
/* left PID: how often "tulip-Harbor-52-quiet" is there as text, as glyphs, and as
   glyphs less the first two, which freed memory loses first. */
int main(int c, char **v) {
    const char *w = "tulip-Harbor-52-quiet";
    size_t n = strlen(w), text = 0, glyphs = 0, end = 0;
    char p[64], l[4096];
    snprintf(p, sizeof p, "/proc/%s/maps", v[1]);
    FILE *f = fopen(p, "r");
    snprintf(p, sizeof p, "/proc/%s/mem", v[1]);
    int m = open(p, O_RDONLY);
    if (c < 2 || !f || m < 0) return 1;
    while (fgets(l, sizeof l, f)) {
        unsigned long a, b;
        char r[8];
        if (sscanf(l, "%lx-%lx %7s", &a, &b, r) != 3 || r[0] != 'r' || r[1] != 'w' || strstr(l, "/dev/")) continue;
        char *d = malloc(b - a);
        size_t got = 0;
        ssize_t k;
        while (got < b - a && (k = pread(m, d + got, b - a - got, a + got)) > 0) got += k;
        for (char *q = d; (q = memmem(q, d + got - q, w, n)); q++) text++;
        /* A number and a place each, twelve bytes; in a message they begin anywhere. */
        for (size_t at = 0; at + 12 * n <= got; at++) {
            #define G(k) (*(uint32_t __attribute__((aligned(1))) *)(d + at + 12 * (k)))
            if (G(5) != G(12) || G(5) != G(15) || G(8) != G(11) || G(3) != G(18)) continue;
            if (G(5) == G(8) || G(8) == G(3) || G(5) == G(3)) continue;
            int numbers = 1;
            for (int i = 2; i < 21; i++) numbers &= G(i) > 0 && G(i) < 65536;
            if (!numbers) continue;
            end++;
            glyphs += G(1) == G(17) && G(0) == G(20);
        }
        free(d);
    }
    printf("%zu %zu %zu\n", text, glyphs, end);
    return 0;
}
E
    cc -shared -fPIC -o "$OUT/let.so" "$OUT/let.c" && cc -O2 -o "$OUT/left" "$OUT/left.c" || { check 0 "the reader was built"; return; }
    export LD_PRELOAD="$OUT/let.so"
    headless "1920x1080 531x299@60" || { unset LD_PRELOAD; check 0 "headless session"; return; }
    unset LD_PRELOAD
    s=$HEADLESS/keys; rm -f "$s"*
    has() { app_tree vergence-passwords | grep -qF -- "$1"; }
    lacks() { ! has "$1"; }
    win() { vctl windows | grep 'native "Passwords" "vergence-passwords"' | head -1 | cut -d' ' -f1; }
    press() { w=$(win); vctl act "$w" "$(vctl tree "$w" | grep -F "button \"$1\"" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')" press >/dev/null; }
    vctl spawn "$TARGET/examples/passwords-stand-in $s open seen" >/dev/null
    wait_for 10 win_up vergence-passwords || { check 0 "the window opened"; return; }
    server=$(spgrep -x vergence-server | head -1)
    window=$(for p in $(spgrep -f passwords-stand-in); do case $(readlink "/proc/$p/exe") in */passwords-stand-in) echo "$p"; break ;; esac; done)
    of_server() { "$OUT/left" "$server"; }
    of_window() { "$OUT/left" "$window"; }

    # The stand-in is the service too, and has them all: what counts is what comes on top.
    s0=$(of_server); w0=$(of_window)
    [ -n "$s0" ] && [ -n "$w0" ] || { check 1 "this system lets nobody read their memory: not looked"; return; }
    press 'Example Shop'; wait_for 5 has 'https://shop.example'
    press Show; wait_for 5 has 'Hidden again in'; sleep 0.5
    s1=$(of_server); w1=$(of_window)
    check "$(yes_if "[ ${s1##* } -gt ${s0##* } ] && [ ${w1%% *} -gt ${w0%% *} ]")" "shown: it is found in both (server $s0, then $s1; window $w0, then $w1)"
    gone() { [ "$(of_server)" = "$s0" ] && [ "$(of_window)" = "$w0" ]; }
    press Hide; wait_for 5 lacks 'Hidden again in'
    check "$(yes_if "wait_for 5 gone")" "hidden: nothing of it is left ($(of_server); $(of_window))"
    press 'Copy Password'; wait_for 5 has 'Copied.'
    press Show; wait_for 5 has 'Hidden again in'; sleep 0.5
    vctl lock now >/dev/null
    check "$(yes_if "wait_for 5 gone")" "after a lock, copied and shown: nothing ($(of_server); $(of_window))"
    vctl lock test-unlock >/dev/null; sleep 1
    press Show; wait_for 5 has 'Hidden again in'; sleep 0.5
    vctl focus "$(win)" >/dev/null; vctl key alt+F4 >/dev/null; wait_for 5 no_window
    check "$(yes_if "wait_for 5 server_gone")" "the window closed: nothing in the server ($(of_server))"
}
no_window() { [ -z "$(win)" ]; }
server_gone() { [ "$(of_server)" = "$s0" ]; }
