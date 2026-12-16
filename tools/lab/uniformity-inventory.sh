#!/bin/sh
# Lists, per app, the places an app builds a part itself that the toolkit
# has or might have: a touch handler or cursor on a drawing, a cursor set by
# hand, scroll bar code of its own, and a file written outside the toolkit's
# helpers. Each hit is for a person to sort: moved to the toolkit, a new
# toolkit part, or the app's own (a graph, a device) with its reason.
# Test code (after #[cfg(test)], tests.rs, tests/) is left out.
# Usage: sh tools/lab/uniformity-inventory.sh [repo]   (prints to stdout)
set -eu
repo=${1:-$(cd "$(dirname "$0")/../.." && pwd)}
cd "$repo"
# Crates that are the toolkit, the server or libraries, not apps.
skip='vergence-(widgets|ui|look|protocol|server|render|scene|raster|text|types|config|harness|options|tls|http|dbus|wl|seat|edid|filter|decode|hymie|hymie-aac|syntax|spell|thumbs|sysinfo|pdf|media|archive|wireguard|power|profile|xsettings|quit|actions|dm|shell|net|remote|term-keeper)$'
pattern='[.]on_touch[(]|[.]cursor[(]|set_cursor[(]|Cursor::[A-Z]|[Ss]croll_?[Bb]ar|fs::write[(]|File::create[(]|OpenOptions::new[(]'
for dir in crates/vergence-*; do
    name=${dir#crates/}
    echo "$name" | grep -Eq "$skip" && continue
    hits=$(find "$dir/src" -name '*.rs' ! -name 'tests.rs' ! -path '*/tests/*' 2>/dev/null | sort | while read -r f; do
        awk -v f="${f#$dir/}" -v pat="$pattern" '
            /#\[cfg\(test\)\]/ { exit }
            $0 ~ pat && $0 !~ /io::Cursor/ { line = $0; sub(/^[ \t]+/, "", line); printf "%s:%d: %s\n", f, FNR, substr(line, 1, 130) }
        ' "$f"
    done)
    [ -z "$hits" ] && continue
    echo "## $name ($(printf '%s\n' "$hits" | wc -l | tr -d ' ') hits)"
    printf '%s\n' "$hits"
    echo
done
