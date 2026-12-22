# A session started again while the last one's sound programs are still
# ending (after `vctl restart`, or a crash): they are waited for, then the
# session's own are started. Taken for its own, they left it without sound.
# Two stand-ins carry the names here, and end by themselves; PipeWire is the
# real one, in the session's own runtime directory, no card opened.
scenario() {
    for p in pipewire wireplumber pipewire-pulse; do
        command -v $p > /dev/null || { echo "  ok   skipped: no $p on this machine"; return 0; }
    done
    conf=$HEADLESS_HOME/.config/wireplumber/wireplumber.conf.d
    mkdir -p "$conf" "$OUT/last"
    cat > "$conf/10-no-devices.conf" <<EOF
wireplumber.profiles = {
  main = {
    hardware.audio = disabled
    hardware.bluetooth = disabled
    hardware.video-capture = disabled
  }
}
EOF
    pids=
    for p in wireplumber pipewire-pulse; do
        cp "$(command -v python3)" "$OUT/last/$p"
        XDG_RUNTIME_DIR=$HEADLESS/run "$OUT/last/$p" -I -c 'import time; time.sleep(9)' > "$OUT/last/$p.log" 2>&1 &
        pids="$pids $!"
    done
    sleep 0.5
    export VERGENCE_SOUND_SERVER=on
    headless "1920x1080 531x299@60"
    up=$?
    unset VERGENCE_SOUND_SERVER
    [ $up = 0 ] || { check 0 "headless session"; kill $pids 2>/dev/null; return; }
    log=${HEADLESS}/server.log
    said() { sed 's/\x1b\[[0-9;]*m//g' "$log" | grep -a -q "$1"; }
    wait_for 8 said "sound server: pipewire started"
    for p in $pids; do check "$(yes_if "kill -0 $p 2>/dev/null")" "the last session's $(cat /proc/$p/comm) still runs as the new one starts"; done
    for p in wireplumber pipewire-pulse; do
        wait_for 15 said "sound server: $p started"
        check "$(yes_if "said 'sound server: $p started'")" "$p of its own is started"
        check "$(yes_if "not said '$p runs already'")" "the last session's $p was not taken for it"
    done
    sleep 1
    check "$(yes_if "[ -S '$HEADLESS/run/pulse/native' ]")" "programs can play through it"
    sed 's/\x1b\[[0-9;]*m//g' "$log" | grep -a 'sound server' > "$OUT/sound.txt"
    kill $pids 2>/dev/null
    wait $pids 2>/dev/null
    rm -f "$conf/10-no-devices.conf"
    rm -rf "$OUT/last"
}
