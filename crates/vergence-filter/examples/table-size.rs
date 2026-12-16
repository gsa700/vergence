//! Lab: what the address table takes from lists, and a lookup's time.
//!
//!     cargo run --release -p vergence-filter --example table-size -- <list files...>

use std::time::Instant;

fn main() {
    let texts: Vec<String> = std::env::args().skip(1).map(|p| std::fs::read_to_string(p).unwrap_or_default()).collect();
    let lists: Vec<_> = texts.iter().map(|t| vergence_filter::parse(t)).collect();
    let refs: Vec<_> = lists.iter().collect();
    let t0 = Instant::now();
    let all = vergence_filter::compile(&refs, vergence_filter::compile::MAX_RULES);
    let t1 = Instant::now();
    let table = vergence_filter::table::Table::build(&refs);
    let rest = vergence_filter::compile_except(&refs, vergence_filter::compile::MAX_RULES, &table.taken, true);
    let styles = vergence_filter::styles::styles(&refs);
    println!(
        "site styles: {} sites, {} selectors",
        styles.len(),
        styles.iter().map(|s| s.selectors.len()).sum::<usize>()
    );
    let t2 = Instant::now();
    let bytes = table.to_bytes();
    if let Some(d) = std::env::var_os("TABLE_JSON_DIR") {
        for (i, f) in rest.filters.iter().enumerate() {
            let _ = std::fs::write(std::path::Path::new(&d).join(format!("rest-{i}.json")), f);
        }
    }
    println!(
        "content rules before: {} in {} filters ({} MB of JSON), {:?}",
        all.rules,
        all.filters.len(),
        all.filters.iter().map(String::len).sum::<usize>() / 1_000_000,
        t1 - t0
    );
    println!(
        "table: {} addresses, {} exceptions, {} sites let be, {} filters taken; file {} MB",
        table.addresses.len(),
        table.exceptions.len(),
        table.let_be.len(),
        table.taken.len(),
        bytes.len() / 1_000_000
    );
    println!(
        "content rules after: {} in {} filters ({} MB of JSON), {:?}",
        rest.rules,
        rest.filters.len(),
        rest.filters.iter().map(String::len).sum::<usize>() / 1_000_000,
        t2 - t1
    );
    let urls = [
        "https://www.example.com/a/b.js?x=1",
        "https://cdn.jsdelivr.net/npm/x.js",
        "https://securepubads.g.doubleclick.net/tag/js/gpt.js",
        "https://a.b.c.d.example.org/img.png",
    ];
    let view = vergence_filter::table::View::new(&bytes).expect("a table");
    let n = 200_000;
    let t3 = Instant::now();
    let mut hits = 0;
    for i in 0..n {
        if view.blocks(urls[i % urls.len()], "https://news.example.com/") {
            hits += 1;
        }
    }
    let per = (Instant::now() - t3) / n as u32;
    println!("lookup: {per:?} each ({hits} of {n} blocked)");
}
