# Disks shows a ZFS pool's vdev tree and a scrub under way, and a Btrfs
# volume's devices, profiles and the estimate of free space. The readings
# are pretend ones from a fixture folder: this machine need not have a pool
# or a Btrfs disk, and the picture shows only the fixture's names.
# Pictures: pool.png, btrfs.png.
scenario() {
    fixture=$OUT/fixture
    rm -rf "$fixture"
    mkdir -p "$fixture"
    cp "$ROOT/crates/vergence-disks/testdata/zpool-list.txt" "$fixture/"
    cp "$ROOT/crates/vergence-disks/testdata/zpool-status-tank.txt" "$fixture/"
    cp "$ROOT/crates/vergence-disks/testdata/disks.txt" "$fixture/"
    cp -a "$ROOT/crates/vergence-disks/testdata/btrfs" "$fixture/"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_DISKS_FIXTURE=$fixture $TARGET/vergence-disks" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-disks"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    check "$(yes_if "vctl windows | grep -q '\"vergence-disks\"'")" "Disks opened"
    w=$(win_index Disks)
    found() { vctl find "$1" | grep -q . && ! vctl find "$1" | grep -q '^nothing at'; }
    press() { n=$(vctl tree | grep -F "button \"$1\"" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'); [ -n "$n" ] && vctl act "$w" "$n" press >/dev/null; sleep 1.5; }
    press tank
    vctl tree > "$OUT/pool-tree.txt"
    check "$(yes_if "grep -q 'Mirror' \"$OUT/pool-tree.txt\"")" "the pool page names the mirror"
    check "$(yes_if "grep -q 'disk-b' \"$OUT/pool-tree.txt\"")" "the faulted disk is in the tree"
    check "$(yes_if "grep -q 'Faulted' \"$OUT/pool-tree.txt\"")" "the faulted disk keeps its state"
    check "$(yes_if "grep -q '35% done' \"$OUT/pool-tree.txt\"")" "the scrub under way says how far it is"
    check "$(yes_if "grep -q '3 read' \"$OUT/pool-tree.txt\"")" "the disk's read errors are shown"
    check "$(yes_if "grep -qE '^[[:space:]]*Log$' \"$OUT/pool-tree.txt\" || grep -q 'Log' \"$OUT/pool-tree.txt\"")" "the log group is named Log"
    # The tree writes button "Scrub". The old pattern button:Scrub could not fail.
    check "$(yes_if "! grep -q 'button \"Scrub\"' \"$OUT/pool-tree.txt\"")" "there is no Scrub button"
    picture Disks pool >/dev/null
    press "Example NVMe 1TB"
    # The Btrfs section sits below the partition list: bring it into view.
    vctl scroll "$w" 400 >/dev/null 2>&1 || true
    sleep 0.5
    vctl tree > "$OUT/btrfs-tree.txt"
    check "$(yes_if "grep -q 'Example NVMe 1TB' \"$OUT/btrfs-tree.txt\"")" "the fixture disk is the one shown"
    check "$(yes_if "grep -q 'DISKFIX0001' \"$OUT/btrfs-tree.txt\"")" "the fixture serial is shown"
    check "$(yes_if "grep -q 'single' \"$OUT/btrfs-tree.txt\"")" "Btrfs data is shown as single"
    check "$(yes_if "grep -q 'mirrored' \"$OUT/btrfs-tree.txt\"")" "Btrfs metadata is shown as mirrored"
    check "$(yes_if "grep -q 'estimate' \"$OUT/btrfs-tree.txt\"")" "free space is said to be an estimate"
    check "$(yes_if "[ \"\$(grep -c 'estimate' \"$OUT/btrfs-tree.txt\")\" -eq 1 ]")" "the Btrfs section is shown once"
    picture Disks btrfs >/dev/null
}
