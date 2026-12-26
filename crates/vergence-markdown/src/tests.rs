use crate::{BlockKind, Html, Inline, Options, parse, parse_with, to_html};

/// The spec's examples, read from its JSON (strings and numbers only: our
/// own small reader, for this file).
fn spec_examples() -> Vec<(u32, String, String, String)> {
    let src = include_str!("../../../data/commonmark/spec-0.31.2.json");
    let mut out = Vec::new();
    let b = src.as_bytes();
    let mut i = 0;
    let (mut md, mut html, mut section, mut num) = (String::new(), String::new(), String::new(), 0u32);
    let mut key = String::new();
    let mut expect_value = false;
    while i < b.len() {
        match b[i] {
            b'"' => {
                let (s, n) = json_string(&src[i..]);
                i += n;
                if expect_value {
                    match key.as_str() {
                        "markdown" => md = s,
                        "html" => html = s,
                        "section" => section = s,
                        _ => {}
                    }
                    expect_value = false;
                } else {
                    key = s;
                }
                continue;
            }
            b':' => expect_value = true,
            b'0'..=b'9' if expect_value => {
                let n = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
                let v: u32 = src[i..i + n].parse().unwrap();
                if key == "example" {
                    num = v;
                }
                expect_value = false;
                i += n;
                continue;
            }
            b'}' => out.push((num, std::mem::take(&mut md), std::mem::take(&mut html), section.clone())),
            _ => {}
        }
        i += 1;
    }
    out
}

fn json_string(s: &str) -> (String, usize) {
    let mut out = String::new();
    let mut chars = s.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return (out, i + 1),
            '\\' => {
                let (_, e) = chars.next().unwrap();
                match e {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'b' => out.push('\u{8}'),
                    'f' => out.push('\u{c}'),
                    'u' => {
                        let hex: String = (0..4).map(|_| chars.next().unwrap().1).collect();
                        let mut v = u32::from_str_radix(&hex, 16).unwrap();
                        if (0xD800..0xDC00).contains(&v) {
                            chars.next();
                            chars.next();
                            let lo: String = (0..4).map(|_| chars.next().unwrap().1).collect();
                            let lo = u32::from_str_radix(&lo, 16).unwrap();
                            v = 0x10000 + ((v - 0xD800) << 10) + (lo - 0xDC00);
                        }
                        out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                    }
                    other => out.push(other),
                }
            }
            c => out.push(c),
        }
    }
    (out, s.len())
}

/// GitHub's extension examples from its spec: (tag, markdown, html).
fn gfm_examples() -> Vec<(String, String, String)> {
    let src = include_str!("../../../data/commonmark/gfm-spec-0.29.txt");
    let fence = "`".repeat(32);
    let mut out = Vec::new();
    let mut lines = src.lines();
    while let Some(l) = lines.next() {
        let Some(tag) = l.strip_prefix(&format!("{fence} example ")) else { continue };
        let mut md = String::new();
        for l in lines.by_ref() {
            if l == "." {
                break;
            }
            md.push_str(l);
            md.push('\n');
        }
        let mut html = String::new();
        for l in lines.by_ref() {
            if l.starts_with(&fence) {
                break;
            }
            html.push_str(l);
            html.push('\n');
        }
        out.push((tag.trim().to_string(), md.replace('→', "\t"), html.replace('→', "\t")));
    }
    out
}

/// Examples this reader does not pass, each with why. Kept short and
/// explained; a new failure fails the test.
const KNOWN: &[(u32, &str)] = &[(25, "named references beyond our short list (&HilbertSpace;)")];

#[test]
fn the_commonmark_spec() {
    let mut failed = Vec::new();
    let all = spec_examples();
    assert!(all.len() > 600, "read {} examples", all.len());
    for (n, md, html, section) in &all {
        let got = to_html(&parse_with(md, Options { github: false }), Html::default());
        if &got != html && !KNOWN.iter().any(|(k, _)| k == n) {
            failed.push(format!("example {n} ({section}):\n--- markdown\n{md}--- want\n{html}--- got\n{got}"));
        }
    }
    let count = failed.len();
    let shown: Vec<_> = failed.into_iter().take(40).collect();
    assert!(count == 0, "{count} of {} failed:\n\n{}", all.len(), shown.join("\n"));
}

#[test]
fn githubs_extensions() {
    let mut failed = Vec::new();
    let all = gfm_examples();
    let mut n = 0;
    for (tag, md, html) in &all {
        let how = Html { tagfilter: tag == "tagfilter" };
        let got = to_html(&parse(md), how);
        n += 1;
        if &got != html {
            failed.push(format!("{tag}:\n--- markdown\n{md}--- want\n{html}--- got\n{got}"));
        }
    }
    assert_eq!(n, 24, "the extension examples");
    assert!(failed.is_empty(), "{} failed:\n\n{}", failed.len(), failed.join("\n"));
}

#[test]
fn blocks_know_their_lines() {
    let doc = parse("# Title\n\nA paragraph\nof two lines.\n\n- one\n- two\n\n```rust\nfn x() {}\n```\n");
    let lines: Vec<(usize, usize)> = doc.blocks.iter().map(|b| (b.lines.first, b.lines.last)).collect();
    assert_eq!(lines, vec![(0, 0), (2, 3), (5, 6), (8, 10)]);
    let BlockKind::List { items, tight, .. } = &doc.blocks[2].kind else { panic!() };
    assert!(tight);
    assert_eq!((items[1].lines.first, items[1].lines.last), (6, 6));
    let BlockKind::Code { info, text } = &doc.blocks[3].kind else { panic!() };
    assert_eq!((info.as_str(), text.as_str()), ("rust", "fn x() {}\n"));
}

#[test]
fn task_list_items() {
    let doc = parse("- [ ] to do\n- [x] done\n- plain\n");
    let BlockKind::List { items, .. } = &doc.blocks[0].kind else { panic!() };
    let tasks: Vec<Option<bool>> = items.iter().map(|i| i.task).collect();
    assert_eq!(tasks, vec![Some(false), Some(true), None]);
    let BlockKind::Paragraph(p) = &items[0].blocks[0].kind else { panic!() };
    assert_eq!(p, &vec![Inline::Text("to do".into())]);
}

#[test]
fn deep_nesting_is_limited_not_a_crash() {
    let quotes = ">".repeat(100_000) + " deep";
    let doc = parse(&quotes);
    assert!(doc.limited);
    let lists = (0..5000).map(|i| format!("{}- x\n", "  ".repeat(i))).collect::<String>();
    assert!(parse(&lists).limited);
    let stars = format!("{}a{}", "*".repeat(50_000), "*".repeat(50_000));
    let doc = parse(&stars);
    assert!(doc.limited);
    let links = "[".repeat(50_000) + "a" + &"](b)".repeat(50_000);
    let _ = parse(&links);
}

/// A wide header over many short rows: each row is filled up to the header's
/// width, so the cells could be the square of the text. Past the limit the
/// lines are text, none of them lost.
#[test]
fn a_tables_missing_cells_are_limited() {
    let n = 3000;
    let text = format!("{}\n{}\n{}", "a|".repeat(n), "-|".repeat(n), "x\n".repeat(n));
    let doc = parse(&text);
    let mut cells = 0;
    let mut rows_read = 0;
    let mut after = 0;
    for b in &doc.blocks {
        match &b.kind {
            BlockKind::Table { head, rows, .. } => {
                cells += head.len() + rows.iter().map(Vec::len).sum::<usize>();
                rows_read += rows.len();
            }
            BlockKind::Paragraph(p) => after += Inline::plain(p).matches('x').count(),
            _ => {}
        }
    }
    assert!(cells <= 2 * n + 200_000, "{cells} cells from {} bytes", text.len());
    assert!(doc.limited);
    assert_eq!(rows_read + after, n, "every line is shown");
    // A sparse table of an ordinary size keeps every row.
    let doc = parse(&format!("{}\n{}\n{}", "a|".repeat(50), "-|".repeat(50), "x\n".repeat(2000)));
    let BlockKind::Table { rows, .. } = &doc.blocks[0].kind else { panic!() };
    assert_eq!((rows.len(), rows[1999].len(), doc.limited), (2000, 50, false));
}

/// Inputs the reference implementations once took time in the square of
/// their length on (cmark's pathological tests): each must stay fast.
#[test]
fn pathological_inputs_are_linear() {
    let n = 30_000;
    let cases: Vec<(&str, String)> = vec![
        ("nested strong emph", "*a **a ".repeat(n) + &" a** a*".repeat(n)),
        ("many emph closers", "a_ ".repeat(n)),
        ("many emph openers", "_a ".repeat(n)),
        ("many link closers", "a]".repeat(n)),
        ("many link openers", "[a".repeat(n)),
        ("mismatched openers and closers", "*a_ ".repeat(n)),
        ("openers and closers multiple of 3", "a**b".to_string() + &"c* ".repeat(n)),
        ("link openers and emph closers", "[ a_".repeat(n)),
        ("nested brackets", "[".repeat(n) + "a" + &"]".repeat(n)),
        ("nested block quotes", ">".repeat(n) + " a"),
        ("backticks", (1..2000).map(|i| format!("e{}", "`".repeat(i))).collect()),
        ("unclosed links", "[a](<b".repeat(n)),
        ("unclosed comments", "</".to_string() + &"<!--".repeat(n)),
        ("unclosed declarations", "<!A ".repeat(n)),
        ("unclosed processing", "<?".repeat(n)),
        ("unclosed cdata", "<![CDATA[".repeat(n)),
        ("tables", "a|b\n-|-\n".to_string() + &"x|y|".repeat(n)),
        ("references", "[a]: b\n".repeat(n) + "[a]"),
        ("entities", "&amp".repeat(n)),
        ("tildes", "~a ~~b ".repeat(n)),
        ("autolinks", "www.a.b_c".repeat(n)),
        ("refused autolinks", "www.a_".repeat(n)),
        ("autolinks with empty parts", "www..a_".repeat(n)),
        ("an autolink's closing parentheses", "http://a.b/".to_string() + &")".repeat(n)),
        ("many autolinks", "*a* www.a.b ".repeat(n * 2)),
        ("delimiter rows of other widths", "a\n".to_string() + &"-|-\n-|-|-\n".repeat(n * 4)),
        ("many tables", "a|b\n-|-\n\n".repeat(n * 4)),
        ("many references", "[a]: b\n".repeat(n * 8)),
    ];
    for (name, input) in cases {
        let t = std::time::Instant::now();
        let _ = parse(&input);
        let took = t.elapsed();
        assert!(took.as_secs_f64() < 2.0, "{name}: {took:?} for {} bytes", input.len());
    }
}

/// Where a refused address says none starts before, none does: what is skipped
/// for speed changes no link.
#[test]
fn a_refused_address_skips_no_other() {
    use crate::autolink::domain;
    let mut rng = vergence_fuzz::Rng::new(0x646f_6d61);
    for _ in 0..vergence_fuzz::iters(20_000) {
        let run: Vec<u8> = (0..rng.below(14)).map(|_| b"ab._.-"[rng.below(6)]).collect();
        for start in 0..run.len() {
            if let Err(none_before) = domain(&run[start..]) {
                for later in start..start + none_before {
                    assert!(
                        domain(&run[later..]).is_err(),
                        "{:?} from {start}: {later}",
                        String::from_utf8_lossy(&run)
                    );
                }
            }
        }
    }
}

/// Damaged Markdown: no panic, no hang, and the HTML writer copes with what
/// comes out.
#[test]
fn fuzz() {
    let seeds: Vec<String> =
        spec_examples().into_iter().map(|e| e.1).chain(gfm_examples().into_iter().map(|e| e.1)).collect();
    let mut rng = vergence_fuzz::Rng::new(0x6d61_726b);
    let pieces = [
        "*", "_", "~~", "`", "[", "]", "(", ")", "<", ">", "!", "\\", "&", "#", "|", "-", "\n", "\t", "    ", "> ",
        "1. ", "- ", "```", "<!--", "www.", "@", ":", "\u{0}", "é", "\u{202e}",
    ];
    for _ in 0..vergence_fuzz::iters(20_000) {
        let mut s = seeds[rng.below(seeds.len())].clone();
        for _ in 0..1 + rng.below(6) {
            let at = (0..=s.len()).filter(|i| s.is_char_boundary(*i)).nth(rng.below(s.len() + 1)).unwrap_or(0);
            match rng.below(4) {
                0 => s.insert_str(at, pieces[rng.below(pieces.len())]),
                1 => {
                    let other = &seeds[rng.below(seeds.len())];
                    s.insert_str(at, other);
                }
                2 => s.truncate(at),
                _ => {
                    let rep = pieces[rng.below(pieces.len())].repeat(1 + rng.below(200));
                    s.insert_str(at, &rep);
                }
            }
        }
        vergence_fuzz::trying("vergence-markdown fuzz", s.as_bytes());
        let t = std::time::Instant::now();
        let doc = parse(&s);
        let _ = to_html(&doc, Html { tagfilter: true });
        assert!(t.elapsed().as_secs_f64() < 1.0, "slow: {:?} for {} bytes", t.elapsed(), s.len());
    }
    // Damaged at the byte level, read as text the way a file is.
    for _ in 0..vergence_fuzz::iters(20_000) {
        let mut b = seeds[rng.below(seeds.len())].clone().into_bytes();
        for _ in 0..1 + rng.below(4) {
            vergence_fuzz::mutate_once(&mut rng, &mut b);
        }
        vergence_fuzz::trying("vergence-markdown fuzz bytes", &b);
        let s = String::from_utf8_lossy(&b);
        let _ = to_html(&parse(&s), Html::default());
        let _ = parse_with(&s, Options { github: false });
    }
}
