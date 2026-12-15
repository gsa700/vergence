# Editor milestone 4, step 2: Markdown drawn by the toolkit's document view
# (vergence-widgets' vmarkdown example), in light and dark: headings,
# paragraphs with bold, italic, code and links, lists, a quote, a code block
# colored by its language, raw HTML shown as text. Checks the meaning tree
# (headings with their levels, a paragraph's link as an item), follows a link
# the way an agent does (Choose), and takes the pictures to look at.
scenario() {
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    d=$OUT/files
    rm -rf "$d"
    mkdir -p "$d"
    cat > "$d/sample.md" <<'EOF'
# Vergence notes

A paragraph with **bold**, *italic*, ***both***, ~~struck~~ and `inline code`,
and [a link to the site](https://example.com/vergence) that wraps along with the words
around it when the window is narrow enough to need it.

## A list

- First, *tight*
- Second, with a [second link](https://example.com/two)
  - Nested one
  - Nested two
- Third

1. One
2. Two

> A quote, set off by a bar.
> It can run to **two** lines.

### Code

```rust
fn main() {
    // A comment.
    let words = "a string";
    println!("{words} {}", 42);
}
```

<div class="raw">Raw HTML, shown as text</div>

| Left | Center | Right |
|:-----|:------:|------:|
| a | **b** | 3 |
| longer cell | `code` | 42 |

- [x] ticked
- [ ] not yet

---

The end.
EOF
    for style in light dark; do
        printf '%s\n' "$kept" | awk '/^\[/ { skip = ($0 == "[appearance]") } !skip' > "$cfg"
        printf '\n[appearance]\ncolor-scheme = "%s"\n' "$style" >> "$cfg"
        headless "1920x1080 531x299@60" || { check 0 "headless session ($style)"; continue; }
        vctl spawn "$TARGET/examples/vmarkdown $d/sample.md" >/dev/null
        i=0; while ! vctl windows | grep -q '"vmarkdown"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 2
        w=$(vctl windows | grep '"vmarkdown"' | head -1 | cut -d' ' -f1)
        vctl tree > "$OUT/tree-$style.txt"
        check "$(yes_if "grep -q 'heading \"Vergence notes\" = \"level 1\"' '$OUT/tree-$style.txt'")" "$style: the title is a heading, level 1"
        check "$(yes_if "grep -q 'heading \"Code\" = \"level 3\"' '$OUT/tree-$style.txt'")" "$style: a level 3 heading"
        check "$(yes_if "grep -q 'text \"A paragraph with bold, italic' '$OUT/tree-$style.txt'")" "$style: the paragraph's words, without the marks"
        check "$(yes_if "grep -q 'Raw HTML, shown as text' '$OUT/tree-$style.txt'")" "$style: raw HTML is there as text"
        picture "Markdown" "markdown-$style" >/dev/null
        para=$(grep 'text "A paragraph' "$OUT/tree-$style.txt" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
        vctl act "$w" "$para" choose "a link to the site" > "$OUT/act-$style.txt"; sleep 1
        check "$(yes_if "vctl windows | grep -q 'Followed https://example.com/vergence'")" "$style: a link followed by its words"
        pid=$(vctl windows | grep '"vmarkdown"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
        sleep 0.5
    done
    printf '%s\n' "$kept" > "$cfg"
}
