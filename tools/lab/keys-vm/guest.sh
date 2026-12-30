#!/bin/bash
# The virtual machine's first program (run.py): the saved passwords' service
# with the real vdm and PAM, a stand-in login screen and display server.
export PATH=/usr/bin
[ $$ = 1 ] || { echo "only in run.py's virtual machine" >&2; exit 1; }
mount -t proc proc /proc
grep -qw vergence.keys-vm /proc/cmdline || exit 1
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
mount -t tmpfs tmpfs /run
mount -t tmpfs tmpfs /tmp
chmod 1777 /tmp
mkdir -m 777 /ctl
for f in greeter desk-1000 desk-1001; do mkfifo -m 666 /ctl/$f /ctl/$f-said; chmod 666 /ctl/$f /ctl/$f-said; done
for n in $(seq 0 12); do [ -e /dev/tty$n ] || mknod /dev/tty$n c 4 $n; done
chmod 700 /var/lib/vdm; chown 1000:1000 /home/tester; chown 1001:1001 /home/other
exec 9>/dev/ttyS1
# Held open here: what a stand-in says just before it goes would be lost otherwise.
exec 10<>/ctl/greeter-said 11<>/ctl/desk-1000-said 12<>/ctl/desk-1001-said
: >/tmp/vdm.log

LOOK=/usr/bin/vergence-server
PW=correct-horse-1; WP=1-esroh-tcerroc
say() { echo "$*" >&9; echo "== $*"; }
check() {
    local name=$1; shift
    if "$@"; then say "PASS $name"; else say "FAIL $name (last: $SAID) $(tail -n 4 /tmp/vdm.log | tr '\n' '|')"; fi
}
as() { local u=$1; shift; setpriv --reuid $u --regid $u --init-groups "$@"; }
# WHO LINE: what the stand-in answers.
tell() { SAID=; echo "$2" >/ctl/$1; read -r -t 30 SAID </ctl/$1-said; }
says() { local want=$1; shift; tell "$@"; [[ $SAID = $want* ]]; }
state() { SAID=$(as $1 $LOOK state $1); }
is() { local i; for i in $(seq 100); do state $1; [ "$SAID" = "$2" ] && return; sleep 0.1; done; return 1; }
# Closed and stays so for as long as a password takes to be tried.
stays_closed() { local i; for i in $(seq 25); do state $1; [ "$SAID" = "Some(Open)" ] && return 1; sleep 0.1; done; is $1 "Some(Closed)"; }
service() { local p; S=; for p in /proc/[0-9]*; do [ "$(readlink $p/exe)" = /usr/libexec/vergence/vergence-keys ] \
    && [ "$(stat -c %u $p/task 2>/dev/null)" ] && grep -q "^Uid:.$1" $p/status && S=${p#/proc/} && return; done; return 1; }
appears() { local i; for i in $(seq 100); do service $1 && return; sleep 0.1; done; return 1; }
gone() { local i; for i in $(seq 60); do [ -e /proc/$1 ] || return 0; sleep 0.1; done; return 1; }
# The login worker: the vdm below vdm that is there while a session runs.
worker() { local p; for p in /proc/[0-9]*; do [ "$(readlink $p/exe)" = /usr/bin/vdm ] && [ ${p#/proc/} != $DAEMON ] && W=${p#/proc/} && return; done; return 1; }
starts() { grep -c "^checking unlocks" /tmp/vdm.log; }
start_vdm() {
    local i before=$(starts)
    vdm >>/tmp/vdm.log 2>&1 9>&- 10>&- 11>&- 12>&- & DAEMON=$!
    # A killed one's sockets are still there: its own word counts, which comes after they are made.
    for i in $(seq 100); do [ "$(starts)" -gt "$before" ] && return; sleep 0.1; done
    return 1
}
search() { SAID=$($LOOK search $1 $WP); [ "$SAID" = "not found" ]; }
seconds() { local a=$(date +%s%N); "$@"; T=$((($(date +%s%N) - a) / 1000000)); }

start_vdm
vdm greeter
check "the login screen is there" says here greeter hello
check "a wrong password is refused" says no greeter "login tester wrong"
check "and starts nothing" eval '! service 1000'
check "the right one logs in" says yes greeter "login tester $PW"
check "the service starts" appears 1000
check "no store yet" is 1000 "Some(None)"
KEY=/var/lib/vdm/keys/1000
check "the machine's key is root's alone" test "$(stat -c '%u %a %s' $KEY 2>/dev/null)" = "0 600 32"
check "its socket is the person's alone" test "$(stat -c '%u %a' /run/vdm/keys/1000)" = "1000 600"
service 1000; cat /proc/$S/status >/tmp/st; cat /proc/$S/limits >/tmp/li; ls -l /proc/$S/fd; ls /proc/$S/fd >/tmp/fd
check "it runs as the person, filtered" eval 'grep -q "^Uid:.1000.1000.1000.1000" /tmp/st && grep -q "^Seccomp:.2" /tmp/st && grep -q "^CapEff:.0*$" /tmp/st'
check "its memory is locked" eval '[ $(sed -n "s/^VmLck:[^0-9]*\([0-9]*\).*/\1/p" /tmp/st) -gt 100 ] && grep -q "Max locked memory *2147483648" /tmp/li'
check "it is the first to go when memory runs out" test "$(cat /proc/$S/oom_score_adj)" = 800
check "it has its two sockets and nothing else of vdm's" test "$(tr '\n' ' ' </tmp/fd)" = "0 1 2 3 4 "
check "the person cannot read it" eval '! as 1000 cat /proc/$S/environ >/dev/null 2>&1 && ! as 1000 cat /usr/libexec/vergence/vergence-keys >/dev/null 2>&1'
check "a password in a process's memory is found" eval '! search 1 && [ "$SAID" = found ]'
worker
check "the login's process forgot the password" search $W
check "vdm never had it" search $DAEMON

# The window, and what it asks the person for. WINDOW ANSWERS WORDS.
P=/usr/bin/vergence-passwords
window() { tell desk-1000 "window $*"; }
asked() { [ "$(cat /tmp/asked-1000 2>/dev/null)" = "$1" ]; }
KEYS=/home/tester/.local/share/vergence/keys
# The empty file it takes its lock on may be there.
nothing_made() { local l=$(ls -A $KEYS 2>&1 | grep -vx lock); [ -z "$l" ] || { SAID="$SAID; in the folder: $l"; false; }; }
# A no makes the next request wait.
rest() { sleep 11; }
window $P $PW make
check "nothing is made while the desk is locked" eval '[[ $SAID = *Closed* ]]'
check "the desk says unlocked" says "Some(true)" desk-1000 unlocked
window /usr/bin/another $PW make
check "a program that is not the window is refused" eval '[[ $SAID = *NotHere* ]]'
SAID=$(as 1000 $P window make)
check "and the window started outside the session" eval '[[ $SAID = *NotHere* ]]'
check "and nothing of it reached a prompt" eval '[ ! -e /tmp/asked-1000 ]'
window $P $PW,not-the-same make
check "another word than PAM took makes no store" eval '[[ $SAID = *Declined* ]] && nothing_made'
check "the prompt said what for" eval '[[ $(cat /tmp/asked-1000) = "Passwords: Start keeping passwords"* ]]'
window $P $PW,$PW,,give-up make
check "given up at the recovery key: no store" eval '[[ $SAID = *Declined* ]] && nothing_made && is 1000 "Some(None)"'
window $P decline make
check "declined: no store, and a wait" eval '[[ $SAID = *Declined*wait:\ 10* ]] && nothing_made'
window $P $PW make
check "the next one has to wait" eval '[[ $SAID = *Wait* ]]'
rest
# A login by a PIN, a touch: PAM's yes without the password.
cp /etc/pam.d/vdm-elevate /tmp/elevate
echo "auth required pam_permit.so" >/etc/pam.d/vdm-elevate; grep -v ^auth /tmp/elevate >>/etc/pam.d/vdm-elevate
window $P $PW make
check "a login that asked for no password makes none" eval '[[ $SAID = *NoPassword* ]] && nothing_made'
cp /tmp/elevate /etc/pam.d/vdm-elevate
window $P $PW,$PW,,slip make
check "a store is made, after a slip of the pen" eval '[[ $SAID = Done* ]] && ! nothing_made'
check "and it is open" is 1000 "Some(Open)"
PAPER=$(cat /tmp/paper); REPAP=$(rev <<<$PAPER)
check "the recovery key is in no log" eval '[ ${#PAPER} = 35 ] && ! grep -q "$PAPER" /tmp/vdm.log'
check "vdm never had it" eval 'SAID=$($LOOK search $DAEMON $REPAP); [ "$SAID" = "not found" ]'
service 1000; check "the service forgot the password" search $S
window $P $PW make
check "never over one that is there" eval '[[ $SAID = *Exists* ]]'
window $P $PW terces-eht
check "an entry is put, and asks nobody" eval '[[ $SAID = Done* ]]'
window $P $PW show
check "it is shown after a yes" eval '[ "$SAID" = "secret the-secret" ]'
check "the prompt named it" asked "Passwords: Show the password of “Example Shop”"
window $P $PW copy
check "and copied" eval '[ "$SAID" = "secret the-secret" ] && asked "Passwords: Copy the password of “Example Shop”"'
window /usr/bin/another $PW show
check "another program gets nothing" eval '[[ $SAID != *secret* ]]'
window $P decline show
check "declined: nothing" eval '[[ $SAID = *Declined*wait:\ 10* ]]'
rest
window $P $PW,escape show
check "Escape while the right password is checked: nothing" eval '[[ $SAID = *Declined* ]]'
# Each no in a row doubles the wait.
sleep 21
window $P decline name=Newsletter
check "a secret under another name is asked about by its own" eval '[[ $SAID = *Declined* ]] && asked "Passwords: Change “Example Shop”: the name to “Newsletter”. It keeps its password"'
sleep 41
window $P $PW show
check "and declined, it has the name it had" asked "Passwords: Show the password of “Example Shop”"
window $P wrong,$PW show & sleep 3
# A wrong password leaves the prompt up; the window goes, and so does it.
rm -f /tmp/withdrawn-1000
for p in /proc/[0-9]*; do [ "$(readlink $p/exe)" = $P ] && kill -9 ${p#/proc/}; done
wait %%
check "a window that is killed takes its prompt along" eval 'for i in $(seq 50); do [ -e /tmp/withdrawn-1000 ] && break; sleep 0.1; done; [ -e /tmp/withdrawn-1000 ]'
window $P $PW show
check "and another cannot take its place at once" eval '[[ $SAID = *Wait* ]]'
sleep 4
check "no name of an entry is in the log" eval '! grep -q "Example\|the-secret" /tmp/vdm.log'
tell desk-1000 locked
check "it is closed" is 1000 "Some(Closed)"
tell desk-1000 unlocked
check "that alone opens nothing" stays_closed 1000
check "an unlock with the password" says yes desk-1000 "unlock $PW"
check "opens it" is 1000 "Some(Open)"
service 1000; check "the service forgot the password" search $S
tell desk-1000 locked
check "a lock closes it" is 1000 "Some(Closed)"
check "a wrong password is refused" says no desk-1000 "unlock wrong"
tell desk-1000 unlocked
check "and opens nothing" stays_closed 1000

check "keys.open asks, and is answered" says 'Ok("your saved' desk-1000 "ask $PW keys.open"
check "it opens" is 1000 "Some(Open)"
tell desk-1000 locked; tell desk-1000 unlocked
check "(closed for the next)" is 1000 "Some(Closed)"
tell desk-1000 "ask $PW login-screen.off"; echo "another prompt: $SAID"
check "another prompt's yes" eval '[[ $SAID = Ok* ]]'
check "opens nothing" stays_closed 1000

tell desk-1000 "ask $PW keys.open"
check "(open for the next)" is 1000 "Some(Open)"
seconds vdm before-sleep; state 1000
check "before sleep it closes" test "$SAID" = "Some(Closed)"
tell desk-1000 "ask $PW keys.open"
check "(open for the next)" is 1000 "Some(Open)"
service 1000; OLD=$S; kill -STOP $OLD
seconds vdm before-sleep
check "one that does not answer is ended before sleep" eval '[ ! -e /proc/$OLD ] || grep -q "^State:.Z" /proc/$OLD/status'
check "within three seconds (it took $T ms)" test $T -lt 3000
gone $OLD
check "another takes its place, closed" eval 'appears 1000 && is 1000 "Some(Closed)"'

service 1000; OLD=$S; kill -STOP $OLD
seconds tell desk-1000 "unlock $PW"
check "an unlock does not wait for a stopped service (it took $T ms)" eval '[[ $SAID = yes* ]] && [ $T -lt 3000 ]'
kill -CONT $OLD
kill -9 $OLD
check "a killed one is started again" eval 'gone $OLD && appears 1000 && is 1000 "Some(Closed)"'
tell desk-1000 unlocked; tell desk-1000 "unlock $PW"
check "and opens with the next unlock" is 1000 "Some(Open)"
tell desk-1000 gone
check "the display server gone closes it" is 1000 "Some(Closed)"
tell desk-1000 unlocked; tell desk-1000 "unlock $PW"
check "(open for the next)" is 1000 "Some(Open)"

# Someone else, on a console of their own, not an administrator.
setsid -c setpriv --reuid 1001 --regid 1001 --init-groups $LOOK session </dev/tty9 >/dev/null 2>&1 &
check "a second person has their own" eval 'appears 1001 && is 1001 "Some(None)"'
check "and not the first's" eval 'SAID=$(as 1001 $LOOK state 1000); [ "$SAID" = None ]'
check "the first's is still open" is 1000 "Some(Open)"
check "one who is no administrator may open their own" says 'Ok("your saved' desk-1001 "ask other-pass-2 keys.open"
service 1001; OLD=$S
tell desk-1001 quit
check "it goes with them" eval 'gone $OLD && [ ! -e /run/vdm/keys/1001 ]'

# One that cannot start is tried again after a growing pause, and said.
rm -rf /home/other/.local; as 1001 mkdir -p /home/other/.local/share/vergence; as 1001 mkfifo /home/other/.local/share/vergence/keys
N=$(grep -c "for other: the service ended" /tmp/vdm.log)
setsid -c setpriv --reuid 1001 --regid 1001 --init-groups $LOOK session </dev/tty9 >/dev/null 2>&1 &
sleep 12; N=$(($(grep -c "for other: the service ended" /tmp/vdm.log) - N)); SAID=$N
check "one that cannot start is not started over and over ($N times in 12 s)" eval '[ $N -ge 2 ] && [ $N -le 4 ]'
tell desk-1001 quit

check "an unlock waits for its password" says "held true" desk-1000 hold
service 1000; OLD=$S
kill -9 $DAEMON; wait $DAEMON 2>/dev/null
check "vdm killed: its service ends, the session does not" eval 'gone $OLD && says "None" desk-1000 unlocked'
start_vdm; tell desk-1000 register
check "the next vdm starts one, closed" eval 'appears 1000 && is 1000 "Some(Closed)"'
tell desk-1000 unlocked; tell desk-1000 "unlock $PW"
check "which opens" is 1000 "Some(Open)"
service 1000; OLD=$S
kill $DAEMON; wait $DAEMON 2>/dev/null
check "vdm restarted the ordinary way: the same" eval 'gone $OLD && start_vdm && says registered desk-1000 register && appears 1000 && is 1000 "Some(Closed)"'

# Out, and in again at once.
service 1000; OLD=$S
tell desk-1000 quit
gone $OLD; check "logged out: no service, no socket" eval '! service 1000 && [ ! -e /run/vdm/keys/1000 ]'
vdm greeter; says here greeter hello
login() { tell greeter "login tester $1 $2"; }
login $PW; check "logged in again" eval '[[ $SAID = yes* ]]'
appears 1000; tell desk-1000 unlocked
check "the login opened it" is 1000 "Some(Open)"
service 1000; OLD=$S
tell desk-1000 quit
for i in $(seq 100); do echo hello >/ctl/greeter; read -r -t 1 SAID </ctl/greeter-said && break; done
login $PW; appears 1000; tell desk-1000 unlocked
check "and once more, the moment the login screen is back" eval '[[ $SAID = "Some(true)" ]] && is 1000 "Some(Open)" && [ $S != $OLD ]'

# A password that has to be changed at the login: the old one opens the store.
tell desk-1000 quit
sed -i 's/^\(tester:[^:]*\):[0-9]*:/\1:0:/' /etc/shadow
for i in $(seq 100); do echo hello >/ctl/greeter; read -r -t 1 SAID </ctl/greeter-said && break; done
login $PW new-horse-battery-3; echo "change: $SAID"
check "an expired password is changed at the login" eval '[[ $SAID = yes* ]]'
appears 1000; tell desk-1000 unlocked
check "and the store opens with the old one" is 1000 "Some(Open)"
worker; check "nothing of it is left in the login's process" search $W
tell desk-1000 locked; tell desk-1000 "unlock new-horse-battery-3"; tell desk-1000 unlocked
check "the new one does not open it, and that is said" is 1000 "Some(OtherPassword)"
NEW=new-horse-battery-3
window $P $NEW,$NEW,$PW change
check "with the old one, it opens with the new one from now on" eval '[[ $SAID = Done* ]] && is 1000 "Some(Open)"'
check "under a new recovery key" eval '[ "$(cat /tmp/paper)" != "$PAPER" ]'
tell desk-1000 locked; tell desk-1000 unlocked; tell desk-1000 "unlock $NEW"
check "and does" is 1000 "Some(Open)"
window $P $NEW show
check "with what was in it" eval '[ "$SAID" = "secret the-secret" ]'

# The ways back in.
PAPER=$(cat /tmp/paper)
window $P $NEW rehtona
check "(another entry)" eval '[[ $SAID = Done* ]]'
window $P $NEW back
check "back to the copy before that" eval '[[ $SAID = Done* ]] && [[ $(cat /tmp/asked-1000) = "Passwords: Go back to your saved passwords as they were on "*"202"* ]]'
window $P $NEW list
check "which has the one entry" eval '[[ $SAID = *"of: 1,"* ]]'
window $P $NEW,$NEW new-key
check "another recovery key" eval '[[ $SAID = Done* ]] && [ "$(cat /tmp/paper)" != "$PAPER" ]'
PAPER=$(cat /tmp/paper); REPAP=$(rev <<<$PAPER)
window $P $NEW older
check "and no copy is left that opens with the old one" eval '[[ $SAID = *"all: []"* ]]'
# This machine's key damaged, as after a disk's fault.
tell desk-1000 quit
head -c 7 /dev/urandom >$KEY
for i in $(seq 100); do echo hello >/ctl/greeter; read -r -t 1 SAID </ctl/greeter-said && break; done
login $NEW; appears 1000; tell desk-1000 unlocked
check "a damaged machine's key: the store is as another machine's" is 1000 "Some(OtherMachine)"
check "the damaged one is set aside, and another is there" eval '[ "$(stat -c %s $KEY.damaged-1)" = 7 ] && [ "$(stat -c "%u %a %s" $KEY)" = "0 600 32" ]'
window $P $NEW,$NEW,00000-00000,give-up recover
check "another word than the recovery key opens nothing" eval '[[ $SAID != Done* ]] && is 1000 "Some(OtherMachine)"'
rest
window $P $NEW,$NEW,$PAPER recover
check "the recovery key opens it" eval '[[ $SAID = Done* ]] && is 1000 "Some(Open)"'
check "and vdm never had it" eval 'SAID=$($LOOK search $DAEMON $REPAP); [ "$SAID" = "not found" ]'
tell desk-1000 locked; tell desk-1000 unlocked; tell desk-1000 "unlock $NEW"
check "from then on the login password does" is 1000 "Some(Open)"
window $P $NEW,$NEW,$PAPER back
check "back to the copy from before, by its recovery key" eval '[[ $SAID = Done* ]] && is 1000 "Some(Open)"'
# The store's file damaged.
tell desk-1000 locked
SIZE=$(stat -c %s $KEYS/store); printf X | dd of=$KEYS/store bs=1 seek=$((SIZE - 1)) conv=notrunc 2>/dev/null
SUM=$(sha256sum <$KEYS/store)
tell desk-1000 unlocked; tell desk-1000 "unlock $NEW"
check "a damaged file is said to be" is 1000 "Some(Damaged)"
window $P $NEW,$NEW,$PAPER back
check "and an older copy takes its place" eval '[[ $SAID = Done* ]] && is 1000 "Some(Open)"'
window $P $NEW show
check "with what was in it" eval '[ "$SAID" = "secret the-secret" ]'
check "the damaged file is kept" eval '[ -n "$SUM" ] && [ "$(sha256sum <$KEYS/store)" != "$SUM" ] && sha256sum $KEYS/* | grep -q "^${SUM%% *}"'
# A backup, opened by another person, whose machine's key is another.
window $P $NEW back-up
check "a backup is made, and asks nobody" eval '[[ $SAID = Done* ]] && [ -s /tmp/backup ]'
chmod 644 /tmp/backup
rm -rf /home/other/.local/share/vergence
setsid -c setpriv --reuid 1001 --regid 1001 --init-groups $LOOK session </dev/tty9 >/dev/null 2>&1 &
check "(someone who has none)" eval 'appears 1001 && is 1001 "Some(None)"'
tell desk-1001 unlocked
OTHER=other-pass-2
tell desk-1001 "window $P $OTHER,$OTHER,$PAPER restore"
check "with the recovery key it opens there" eval '[[ $SAID = Done* ]] && is 1001 "Some(Open)"'
tell desk-1001 "window $P $OTHER show"
check "and has what was in it" eval '[ "$SAID" = "secret the-secret" ]'
tell desk-1001 "window $P $OTHER,$OTHER,$PAPER restore"
check "the same once more adds nothing" eval '[[ $SAID = "Added { added: 0, here: 1,"* ]]'
tell desk-1001 quit
# Everything in a file.
window $P decline export
check "an export: declined, and nothing is written" eval '[[ $SAID = *Declined* ]] && [ -e /tmp/export ] && [ ! -s /tmp/export ]'
check "and the prompt says what it is" eval '[[ $(cat /tmp/asked-1000) = "Passwords: Write the 1 entry of your saved passwords, unprotected, to a file"* ]]'
rm -f /tmp/export; rest
window $P $NEW export
check "exported" eval '[ "$SAID" = "Exported { entries: 1, partly: 0 }" ] && grep -q "\"the-secret\"" /tmp/export'
check "for the person alone" test "$(stat -c '%u %a' /tmp/export)" = "1000 600"

# Hostile programs. First that the looks do see something: root may do what they may not.
service 1000; OLD=$S
echo "/tmp/core.%p" >/proc/sys/kernel/core_pattern; ulimit -c unlimited
SAID=$($LOOK attack $S); echo "root could: $SAID"
check "(the attacks work, for root)" eval '[[ $SAID = *mem,*maps* ]]'
SAID=$(as 1000 $LOOK attack $S)
check "a program of the person's reaches nothing of the service" test "$SAID" = nothing
tell desk-1000 "window /usr/bin/another x attack $S"
check "nor one started in the session" test "$SAID" = nothing
SAID=$(as 1001 $LOOK attack $S)
check "nor someone else's" test "$SAID" = nothing
check "whose connection is dropped at once" eval 'SAID=$(as 1001 bash -c "$LOOK state 1000"); [ "$SAID" = None ]'
rm -f /tmp/asked-1000
tell desk-1000 "window /usr/bin/another decline slip-in $S show"
check "one that turns into the window is asked about like it" eval '[[ $SAID = *Declined* ]] && asked "Passwords: Show the password of “Example Shop”"'
rest
# An older copy put in the store's place while it is open: what is saved next is what is open.
tell desk-1000 "window $P $NEW back-up"; as 1000 cp $KEYS/store /tmp/earlier
window $P $NEW rehtona
as 1000 cp /tmp/earlier $KEYS/store
window $P $NEW terces-driht
window $P $NEW list
check "a file exchanged under the open store costs no entry" eval '[[ $SAID = *"of: 3,"* ]]'
tell desk-1000 locked; tell desk-1000 unlocked; tell desk-1000 "unlock $NEW"; is 1000 "Some(Open)"
window $P $NEW list
check "nor after a lock" eval '[[ $SAID = *"of: 3,"* ]]'
# Two ask at once: one prompt, and its yes is for its own.
tell desk-1000 "window-behind $P wait show"; sleep 1
window $P $NEW copy; FIRST=$SAID
check "a second request while one waits gets no secret" eval '[[ $FIRST != secret* ]]'
for p in /proc/[0-9]*; do [ "$(readlink $p/exe)" = $P ] && kill -9 ${p#/proc/}; done
sleep 8
# Flooded, and a lock all the same.
service 1000; OLD=$S; rm -f /tmp/enough
FLOOD=
for at in keys/1000 keys/1000 unlock elevate session; do as 1000 /usr/bin/another flood /run/vdm/$at & FLOOD="$FLOOD $!"; done
sleep 3
seconds tell desk-1000 locked
sleep 1; 
seconds tell desk-1000 "unlock $NEW"
check "and an unlock is answered meanwhile (it took $T ms)" eval '[[ $SAID = yes* ]] && [ $T -lt 4000 ]'
# A prompt is answered too, in the middle of it.
P2=$SAID; tell desk-1000 "ask $NEW login-screen.off"; ASKED=$SAID; SAID=$P2
check "and a prompt's answer arrives ($ASKED)" eval '[[ $ASKED = *Ok* ]]'
tell desk-1000 locked; : >/tmp/enough; ENDED=$SAID
check "(the flood ends)" eval 'for p in $FLOOD; do gone $p || { SAID="$p $(cat /proc/$p/stat /proc/$p/wchan)"; false; } || break; done'
SAID=$ENDED
check "flooded from all sides, a lock is heard (it took $T ms)" eval '[ "$SAID" = "Some(true)" ] && [ $T -lt 2000 ]'
check "it closed" is 1000 "Some(Closed)"
check "vdm and the service are the ones they were" eval '[ -e /proc/$DAEMON ] && service 1000 && [ $S = $OLD ]'
tell desk-1000 unlocked; tell desk-1000 "unlock $NEW"
check "and an unlock opens it again" is 1000 "Some(Open)"
# Made to fall over by the person's own program: no core of it, and closed.
as 1000 kill -ABRT $OLD
check "killed with a core asked for: there is none" eval 'gone $OLD && [ -z "$(ls /tmp/core.* 2>/dev/null)" ]'
check "and another takes its place, closed" eval 'appears 1000 && is 1000 "Some(Closed)"'
tell desk-1000 unlocked; tell desk-1000 "unlock $NEW"; YES=$SAID
check "which an unlock opens too (vdm: $YES)" is 1000 "Some(Open)"
# On a drive that never answers, and a lock.
[ -e /fuse.ko* ] && insmod /fuse.ko*
mkdir /tmp/drive && { $LOOK drive /tmp/drive & }
for i in $(seq 50); do [ -e /tmp/drive/file ] && break; sleep 0.1; done
service 1000; OLD=$S
tell desk-1000 "window-behind $P $NEW hang"
for i in $(seq 100); do [ -e /tmp/hangs ] && break; sleep 0.1; done
SAID=$(cat /tmp/behind)
check "a drive that takes a write and does not answer" eval '[ -e /tmp/hangs ] && [ -e /proc/$OLD ]'
check "the service goes on meanwhile" is 1000 "Some(Open)"
check "(what it writes is in its memory)" eval 'SAID=$($LOOK search $OLD terces-eht); [ "$SAID" = found ]'
check "a lock is heard" says "Some(true)" desk-1000 locked
check "and the passwords are closed" is 1000 "Some(Closed)"
check "and nothing of them is left in memory" eval 'SAID=$($LOOK search $OLD terces-eht); [ "$SAID" = "not found" ]'
tell desk-1000 unlocked; tell desk-1000 "unlock $NEW"
check "and they open again, in the same service" eval 'is 1000 "Some(Open)" && service 1000 && [ $S = $OLD ]'
check "no recovery key is in the log" eval '! grep -q "$PAPER" /tmp/vdm.log'

cat /tmp/vdm.log
check "no password in the log" eval '! grep -q "horse\|other-pass" /tmp/vdm.log'
say over
sleep 1000
