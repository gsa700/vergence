# Settings > VPN: the page is there under Connections and says what it can
# of the tunnels vdm keeps: the list (empty on a test machine), or that the
# vdm running does not keep VPNs yet. Where there is a list, "Add a VPN…"
# opens the file dialog. Nothing is added: that takes an administrator at
# the prompt, and the tunnels themselves are tools/linux/wireguard-check.sh's.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    w_of() { vctl windows | grep "\"vergence-settings\"" | head -1 | cut -d" " -f1; }
    node() { vctl find "* > $1" | head -1 | sed -E "s/.*#([0-9]+).*/\1/"; }
    vctl spawn "$TARGET/vergence-settings --page vpn" >/dev/null
    i=0; while [ -z "$(w_of)" ]; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2.5
    w=$(w_of)
    pid=$(vctl windows | grep "\"vergence-settings\"" | head -1 | sed -E "s/.* pid ([0-9]+).*/\1/")
    vctl tree > "$OUT/tree.txt"
    check "$(yes_if "grep -q \"Private tunnels to another network\" \"$OUT/tree.txt\"")" "the page opens by its name (--page vpn)"
    check "$(yes_if "grep -q \"VPN\" \"$OUT/tree.txt\" && grep -q \"Bluetooth\\|Network\" \"$OUT/tree.txt\"")" "VPN is in the sidebar, with the connections"
    shot MEM-1 page >/dev/null
    if grep -q "VPNs cannot be shown" "$OUT/tree.txt"; then
        check "$(yes_if "grep -q \"login service\" \"$OUT/tree.txt\"")" "no list from vdm: the page says why"
    else
        check "$(yes_if "grep -q \"No VPN yet\\|switch:\" \"$OUT/tree.txt\"")" "the list from vdm (none kept, or each with its switch)"
        before=$(vctl windows | wc -l)
        vctl act "$w" "$(node "button:Add a VPN")" press >/dev/null; sleep 1.5
        vctl windows > "$OUT/windows.txt"
        check "$(yes_if "grep -q \"Add a VPN\" \"$OUT/windows.txt\" && [ \"\$(wc -l < \"$OUT/windows.txt\")\" -gt \"$before\" ]")" "Add a VPN… opens the file dialog"
        shot MEM-1 dialog >/dev/null
    fi
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 0.5
}
