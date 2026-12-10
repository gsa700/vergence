#!/bin/sh
# Checks tools/linux/vergence-bluetooth.conf against a real dbus-daemon: on a
# private bus set up as the system's is (BlueZ's policy read first, ours after
# it) with a stand-in that answers as org.bluez, each call is tried as an
# ordinary account and as the account BlueZ's policy gives everything to
# (root on a real system; here whoever runs this, in a second pass).
#
#   sh tools/linux/bluetooth-policy-check.sh
#
# Needs dbus-daemon, dbus-send and dbus-test-tool (Void: the dbus package).
# Uses BlueZ's own bluetooth.conf where it is installed, else a copy of its
# rules. Touches nothing of the system's: no root, its own socket, its own
# directory (removed at the end). Exit 0 when every call went as expected.
#
# Run it after changing the policy, and when BlueZ adds an interface.

set -u
here=$(cd "$(dirname "$0")" && pwd)
for p in dbus-daemon dbus-send dbus-test-tool; do
    command -v "$p" >/dev/null || { echo "bluetooth-policy-check: $p is not installed" >&2; exit 2; }
done
me=$(id -un)
[ "$(id -u)" != 0 ] || { echo "bluetooth-policy-check: run it as an ordinary account (root is let do everything)" >&2; exit 2; }
T=$(mktemp -d "${TMPDIR:-/tmp}/vergence-bluetooth-policy.XXXXXX")
daemon=
echo_pid=
stop() {
    [ -n "$echo_pid" ] && kill "$echo_pid" 2>/dev/null
    [ -n "$daemon" ] && kill "$daemon" 2>/dev/null
    wait 2>/dev/null
    echo_pid=
    daemon=
}
trap 'stop; rm -rf "$T"' EXIT INT TERM
mkdir "$T/first" "$T/after"

theirs=/usr/share/dbus-1/system.d/bluetooth.conf
if [ -f "$theirs" ]; then
    cp "$theirs" "$T/bluetooth.conf.in"
    echo "BlueZ's policy: $theirs"
else
    cat > "$T/bluetooth.conf.in" <<'EOF'
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <policy user="root">
    <allow own="org.bluez"/>
    <allow send_destination="org.bluez"/>
    <allow send_interface="org.bluez.Agent1"/>
    <allow send_interface="org.freedesktop.DBus.ObjectManager"/>
    <allow send_interface="org.freedesktop.DBus.Properties"/>
  </policy>
  <policy context="default">
    <allow send_destination="org.bluez"/>
  </policy>
</busconfig>
EOF
    echo "BlueZ's policy: not installed here; a copy of its rules (5.88)"
fi
# The stand-in may own the name, whoever runs this.
printf '<busconfig><policy context="default"><allow own="org.bluez"/></policy></busconfig>\n' > "$T/first/zz-stand-in.conf"
# Ours as tools/install.sh writes it: under the line that marks it as the
# installer's. (That line once held two dashes together, which an XML comment
# may not: the bus used none of the file, and nothing here saw it.)
mark=$(sed -n 's/.*echo "\(<!-- Written by[^"]*-->\)".*/\1/p' "$here/../install.sh" | head -1)
[ -n "$mark" ] || { echo "bluetooth-policy-check: tools/install.sh no longer marks the policy file as this expects" >&2; exit 2; }
{ printf '%s\n' "$mark"; cat "$here/vergence-bluetooth.conf"; } > "$T/after/vergence-bluetooth.conf"
cat > "$T/bus.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>system</type>
  <auth>EXTERNAL</auth>
  <listen>unix:path=$T/bus</listen>
  <policy context="default">
    <allow user="*"/>
    <deny own="*"/>
    <deny send_type="method_call"/>
    <allow send_type="signal"/>
    <allow send_requested_reply="true" send_type="method_return"/>
    <allow send_requested_reply="true" send_type="error"/>
    <allow receive_type="method_call"/>
    <allow receive_type="method_return"/>
    <allow receive_type="error"/>
    <allow receive_type="signal"/>
    <allow send_destination="org.freedesktop.DBus" send_interface="org.freedesktop.DBus"/>
  </policy>
  <includedir>$T/first</includedir>
  <includedir>$T/after</includedir>
</busconfig>
EOF

wrong=0
# call <expected: no|yes> <words> <path> <interface> <member>
call() {
    out=$(dbus-send --bus="unix:path=$T/bus" --print-reply --reply-timeout=3000 --dest=org.bluez "$3" "$4.$5" 2>&1)
    case "$out" in
        *AccessDenied*) got=no ;;
        *"method return"*) got=yes ;;
        *) got="? $(printf '%s' "$out" | head -1)" ;;
    esac
    if [ "$got" = "$1" ]; then mark=ok; else mark=WRONG; wrong=$((wrong + 1)); fi
    [ "$got" = no ] && said=refused || said=let
    [ "$got" = no ] || [ "$got" = yes ] || said=$got
    printf '  %-5s %-42s %s\n' "$mark" "$2" "$said"
}

# pass <who BlueZ's policy calls root> <root's calls expected: no|yes>
pass() {
    sed "s/<policy user=\"root\">/<policy user=\"$1\">/" "$T/bluetooth.conf.in" > "$T/first/bluetooth.conf"
    dbus-daemon --config-file="$T/bus.conf" --nofork 2>"$T/daemon.log" &
    daemon=$!
    i=0
    while [ ! -S "$T/bus" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    [ -S "$T/bus" ] || { echo "bluetooth-policy-check: the test bus did not start:" >&2; cat "$T/daemon.log" >&2; exit 2; }
    # A file the bus cannot read is passed over with a line in its log, and
    # every rule in it with it.
    if grep -q "Encountered error" "$T/daemon.log"; then
        echo "bluetooth-policy-check: the bus could not read a policy file:" >&2
        grep "Encountered error" "$T/daemon.log" | head -2 >&2
        exit 1
    fi
    DBUS_SESSION_BUS_ADDRESS="unix:path=$T/bus" dbus-test-tool echo --session --name=org.bluez >/dev/null 2>&1 &
    echo_pid=$!
    sleep 0.5
    dev=/org/bluez/hci0/dev_AA_BB_CC_00_11_22
    # Root's alone.
    call "$2" "the pairing agent (RegisterAgent)" /org/bluez org.bluez.AgentManager1 RegisterAgent
    call "$2" "looking for devices (StartDiscovery)" /org/bluez/hci0 org.bluez.Adapter1 StartDiscovery
    call "$2" "forgetting a device (RemoveDevice)" /org/bluez/hci0 org.bluez.Adapter1 RemoveDevice
    call "$2" "pairing (Pair)" $dev org.bluez.Device1 Pair
    call "$2" "pairing given up (CancelPairing)" $dev org.bluez.Device1 CancelPairing
    call "$2" "the admin policy" /org/bluez/hci0 org.bluez.AdminPolicySet1 SetServiceAllowList
    call "$2" "an adapter's settings (hci0)" /org/bluez/hci0 org.freedesktop.DBus.Properties Set
    call "$2" "an adapter's settings (hci3)" /org/bluez/hci3 org.freedesktop.DBus.Properties Set
    # Everyone's: reading, and what the session's sound service calls.
    call yes "reading BlueZ's objects" / org.freedesktop.DBus.ObjectManager GetManagedObjects
    call yes "reading an adapter's properties" /org/bluez/hci0 org.freedesktop.DBus.Properties GetAll
    call yes "a device's properties" $dev org.freedesktop.DBus.Properties Set
    call yes "a transport's properties (the volume)" $dev/sep1/fd0 org.freedesktop.DBus.Properties Set
    call yes "connecting a paired device" $dev org.bluez.Device1 Connect
    call yes "connecting one profile" $dev org.bluez.Device1 ConnectProfile
    call yes "sound's endpoints (Media1)" /org/bluez/hci0 org.bluez.Media1 RegisterApplication
    call yes "sound's profiles (ProfileManager1)" /org/bluez org.bluez.ProfileManager1 RegisterProfile
    call yes "a headset's battery" /org/bluez/hci0 org.bluez.BatteryProviderManager1 RegisterBatteryProvider
    stop
    rm -f "$T/bus"
}

echo "An ordinary account:"
pass root no
echo "The account BlueZ's policy gives everything to (root, on a real system):"
pass "$me" yes
if [ "$wrong" -eq 0 ]; then
    echo "bluetooth-policy-check: every call went as expected"
else
    echo "bluetooth-policy-check: $wrong call(s) went the wrong way" >&2
    exit 1
fi
