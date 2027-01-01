# Welcome with a Wi-Fi card that comes after the window (firmware slow to
# load): its row appears by itself, a network joined leads back to Welcome, and
# the row says so. The card is a dummy interface, and wpa_supplicant a stand-in,
# in namespaces of the window's own: nothing of this machine's is touched.
# Skipped where those, or python3, are not to be had.
scenario() {
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    unshare -rnm ip link add wlan9 type dummy 2>/dev/null || { echo "  skip no namespaces, or no dummy interfaces"; return; }
    cat >"$OUT/supplicant.py" <<'PY'
import os, socket, sys
at = "/run/wpa_supplicant/wlan9"
s = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
s.bind(at)
hears, joined = set(), False
while True:
    asked, who = s.recvfrom(4096)
    asked = asked.decode()
    print(asked, flush=True)
    say = "OK\n"
    if asked == "ATTACH":
        hears.add(who)
    elif asked == "ADD_NETWORK":
        say = "0\n"
    elif asked == "STATUS":
        say = "wpa_state=COMPLETED\nssid=Harbor\nbssid=02:00:00:00:00:01\nid=0\n" if joined else "wpa_state=INACTIVE\n"
    elif asked.startswith("SCAN_RESULTS"):
        say = "bssid / frequency / signal level / flags / ssid\n02:00:00:00:00:01\t2437\t-48\t[ESS]\tHarbor\n"
    elif asked.startswith("LIST_NETWORKS"):
        say = "network id / ssid / bssid / flags\n" + ("0\tHarbor\tany\t[CURRENT]\n" if joined else "")
    elif asked.startswith("GET_NETWORK") or asked == "SIGNAL_POLL":
        say = "FAIL\n"
    s.sendto(say.encode(), who)
    if asked.startswith("SELECT_NETWORK"):
        joined = True
        for h in hears:
            s.sendto(b"<3>CTRL-EVENT-CONNECTED - Connection to 02:00:00:00:00:01 completed [id=0 id_str=]", h)
PY
    cat >"$OUT/apart.sh" <<'SH'
# In namespaces of its own: the window, and the card when it is asked for.
out=$1; program=$2
mkdir -p "$out/run"
mount --rbind /run "$out/run" && mount -t tmpfs none /run && mkdir -p /run/user /run/wpa_supplicant || exit 1
mount --rbind "$out/run/user" /run/user
"$program" --welcome &
while [ ! -e "$out/card" ]; do sleep 0.1; done
ip link add wlan9 type dummy
sleep 3
python3 -I "$out/supplicant.py" >"$out/supplicant.txt" 2>&1 &
s=$!
wait %1
kill $s
SH
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "unshare -rnm sh $OUT/apart.sh $OUT $TARGET/vergence-settings" >/dev/null
    has() { vctl tree | grep -qF -- "$1"; }
    node() { vctl tree | grep -F "$1" | head -1 | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$w" "$(node "$1")" press >/dev/null; }
    wait_for 10 win_up vergence-welcome
    w=$(vctl windows | grep '"vergence-welcome"' | head -1 | cut -d' ' -f1)
    wait_for 5 has 'button "Try Vergence"'
    check "$(yes_if "! has 'Wi-Fi'")" "no card: no word of Wi-Fi"
    touch "$OUT/card"
    check "$(yes_if "wait_for 6 has 'button \"Choose a Wi-Fi network\"'")" "a card comes: its row with it, the window open all the while"
    check "$(yes_if "wait_for 12 has 'Wi-Fi: Not connected'")" "and it is ready once wpa_supplicant is"
    shot MEM-1 row >/dev/null
    press 'button "Choose a Wi-Fi network"'
    check "$(yes_if "wait_for 15 has 'button \"Join Harbor\"'")" "the networks in range"
    press 'button "Join Harbor"'
    check "$(yes_if "wait_for 8 has 'button \"Try Vergence\"'")" "joined: back at Welcome"
    check "$(yes_if "wait_for 5 has 'Wi-Fi: Connected to Harbor'")" "which says so"
    shot MEM-1 joined >/dev/null
    press 'button "Try Vergence"'
    sleep 1
}
