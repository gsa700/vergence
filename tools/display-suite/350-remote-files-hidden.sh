# Hidden items among files copied on another computer (remote files milestone
# 1, step 7): asked about before anything comes, by name, and left out or
# copied as said. And the files themselves are offered to no Wayland program,
# nor taken from one that says they are another computer's. The two sessions
# are remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
WAYLAND=on
scenario() {
    pair hidden-test || return
    back=$base/back there=$base/there w=$base/wayland
    mkdir -p "$back" "$w"
    echo words >"$w/copy.txt"
    on_far "mkdir -p '$there'; echo photo >'$there/photo.txt'; echo 'echo owned' >'$there/.zshenv'"
    only() { [ "$(ls -A "$back" | tr '\n' ' ')" = "$1 " ]; }
    viewer
    show_there "$there"; key ctrl+h 0.6; key ctrl+a 0.6; key ctrl+c 1
    show_here "$back"; key ctrl+v
    check "$(yes_if "until_ 10 near_says \"'zshenv.*hidden item'\"")" "a hidden item among them is named and asked about"
    check "$(yes_if "[ -z \"\$(ls -A '$back')\" ]")" "before anything comes"
    shot MEM-1 asks >/dev/null
    press_button "Leave out"
    check "$(yes_if "until_ 10 only photo.txt")" "left out, the rest comes ($(ls -A "$back" | tr '\n' ' '))"
    rm -f "$back"/*
    go vergence-files; key ctrl+v
    until_ 10 near_says "'hidden item'"; press_button "Copy"
    check "$(yes_if "until_ 10 only \"'.zshenv photo.txt'\"")" "or copied too, if so said"

    # What a program of Wayland's sees of it, which may be a sandboxed one.
    command -v python3 >/dev/null || { echo "  .. skipped: python3 is not installed"; pair_ends; return; }
    show_here "$back"; key ctrl+a 0.4; key ctrl+c
    vctl spawn "$base/as.sh $base/wayland.pid python3 $ROOT/tools/display-suite/wayland-clip.py $w" >/dev/null
    there near wayland-clip; go wayland-clip; sleep 0.5
    check "$(yes_if "grep -q text/plain '$w/kinds' && ! grep -q x-vergence '$w/kinds' && near clipboard | grep -q x-vergence-files/1")" "a Wayland program is offered their names, not the files"
    key f
    check "$(yes_if "until_ 5 [ -f '$w/pasted.files' ] && [ ! -s '$w/pasted.files' ]")" "and has nothing if it asks for them"
    key o
    check "$(yes_if "near clipboard | grep -q text/plain && ! near clipboard | grep -qE 'x-vergence-files|elsewhere'")" "nor can it offer files as another computer's"
    end wayland
    pair_ends
}
