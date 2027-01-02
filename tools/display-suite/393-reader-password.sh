# A PDF with a password, in Reader: a wrong one is said to be wrong; while one is
# tried by a helper that does not answer (stopped here) the window goes on, and
# says that it is opening; the right one opens it. And a search for a letter that
# is there more often than matches are kept says so.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    python3 -I - "$OUT" <<'PY'
import hashlib, sys
pad = bytes.fromhex("28BF4E5E4E758A4164004E56FFFA01082E2E00B6D0683E802F0CA9FE6453697A")
def rc4(key, data):
    s, j = list(range(256)), 0
    for i in range(256):
        j = (j + s[i] + key[i % len(key)]) % 256
        s[i], s[j] = s[j], s[i]
    out, i, j = bytearray(), 0, 0
    for b in data:
        i = (i + 1) % 256; j = (j + s[i]) % 256
        s[i], s[j] = s[j], s[i]
        out.append(b ^ s[(s[i] + s[j]) % 256])
    return bytes(out)
def pdf(text, secret):
    extra = b""
    if secret:
        word, doc = (secret + pad)[:32], b"0123456789abcdef"
        owner = rc4(hashlib.md5(word).digest()[:5], word)
        key = hashlib.md5(word + owner + (0xFFFFFFFC).to_bytes(4, "little") + doc).digest()[:5]
        text = rc4(hashlib.md5(key + (4).to_bytes(3, "little") + b"\0\0").digest()[:10], text)
        extra = b"/ID[<%s><%s>]/Encrypt<</Filter/Standard/V 1/R 2/P -4/O<%s>/U<%s>>>" % (
            doc.hex().encode(), doc.hex().encode(), owner.hex().encode(), rc4(key, pad).hex().encode())
    parts = [b"<</Type/Catalog/Pages 2 0 R>>", b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
             b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
             b"<</Length %d>>stream\n" % len(text) + text + b"\nendstream", b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"]
    out, at = b"%PDF-1.4\n", []
    for n, p in enumerate(parts, 1):
        at.append(len(out)); out += b"%d 0 obj" % n + p + b"\nendobj\n"
    start = len(out)
    out += b"xref\n0 6\n0000000000 65535 f \n" + b"".join(b"%010d 00000 n \n" % a for a in at)
    return out + b"trailer<</Size 6/Root 1 0 R" + extra + b">>\nstartxref\n%d\n%%%%EOF\n" % start
open(sys.argv[1] + "/locked.pdf", "wb").write(pdf(b"BT /F 24 Tf 50 700 Td (Opened) Tj ET", b"zebra"))
line = b"(" + b"e" * 100 + b") Tj 0 -6 Td "
open(sys.argv[1] + "/many.pdf", "wb").write(pdf(b"BT /F 4 Tf 20 780 Td " + line * 120 + b"ET", b""))
PY
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-reader $OUT/locked.pdf" >/dev/null
    has() { vctl tree | grep -qF -- "$1"; }
    try() { vctl type "$1" >/dev/null; sleep 0.3; vctl key Return >/dev/null; }
    wait_for 10 has 'is protected by a password' || { check 0 "the password is asked for"; return; }
    try horse
    check "$(yes_if "wait_for 5 has 'That password does not open it.'")" "a wrong password is said to be wrong"
    reader=$(vctl windows | grep '"vergence-reader"' | grep -oE 'pid[ =][0-9]+' | grep -oE '[0-9]+' | head -1)
    [ -n "$reader" ] || reader=$(pgrep -f "^$TARGET/vergence-reader $OUT/locked.pdf" | head -1)
    helper=$(pgrep -P "$reader" | head -1)
    check "$(yes_if "[ -n '$helper' ]")" "its helper: $helper"
    kill -STOP "$helper"
    try zebra
    check "$(yes_if "wait_for 3 has 'Opening…'")" "the window goes on while the helper does not answer"
    shot MEM-1 opening >/dev/null
    kill -CONT "$helper"
    check "$(yes_if "wait_for 8 has 'Page 1 of 1'")" "the right password opens it"
    shot MEM-1 opened >/dev/null

    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-reader $OUT/many.pdf" >/dev/null
    sleep 2
    vctl key ctrl+f >/dev/null; sleep 1; vctl type "e" >/dev/null
    check "$(yes_if "wait_for 8 has 'More than 10,000 found'")" "a search with too many matches ends and says so"
    shot MEM-1 many >/dev/null
}
