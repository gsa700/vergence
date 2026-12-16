# Idle wakes by thread (not for the suite): each app left alone ten
# seconds, the keyboard in Calculator, and per thread how often it woke.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 headless; return; }
    vctl spawn "$TARGET/vergence-calc" >/dev/null; sleep 2
    for app in term browser edit reader disks hw albumwall files; do
        vctl spawn "$TARGET/vergence-$app" >/dev/null
        i=0; while ! vctl windows | grep -q "\"vergence-$app\""; do sleep 0.2; i=$((i + 1)); [ $i -gt 60 ] && break; done
        pid=$(vctl windows | grep "\"vergence-$app\"" | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
        calc=$(vctl windows | grep '"vergence-calc"' | head -1 | cut -d' ' -f1)
        vctl focus "$calc" >/dev/null; vctl pointer 5 5 >/dev/null
        sleep 4
        for t in /proc/$pid/task/*; do echo "${t##*/} $(cat $t/comm | tr ' ' _) $(awk '/^voluntary/ {print $2}' $t/status)"; done > "$OUT/$app.a"
        sleep 10
        for t in /proc/$pid/task/*; do echo "${t##*/} $(cat $t/comm | tr ' ' _) $(awk '/^voluntary/ {print $2}' $t/status)"; done > "$OUT/$app.b"
        echo "== $app" >> "$OUT/threads.txt"
        awk 'NR==FNR {w[$1]=$3; next} { d = $3 - ($1 in w ? w[$1] : 0); if (d > 0) print "   " $2, d }' "$OUT/$app.a" "$OUT/$app.b" | sort -k2 -nr >> "$OUT/threads.txt"
        check 1 "$app measured"
        kill "$pid" 2>/dev/null; sleep 1
    done
}
