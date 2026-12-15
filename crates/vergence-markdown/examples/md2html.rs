//! Reads Markdown on standard input and writes the spec's HTML: for looking
//! at what the reader makes of a file. `cargo run -p vergence-markdown
//! --example md2html < README.md`

use std::io::Read;

fn main() {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).expect("standard input");
    let t = std::time::Instant::now();
    let doc = vergence_markdown::parse(&text);
    let took = t.elapsed();
    print!("{}", vergence_markdown::to_html(&doc, vergence_markdown::Html::default()));
    eprintln!("{} bytes read in {took:?}{}", text.len(), if doc.limited { " (limited)" } else { "" });
}
