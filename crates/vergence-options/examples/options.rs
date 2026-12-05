//! Try the harvester: `options <command>...` prints what it finds for each
//! command (read fresh, not kept); `options --coverage` counts how many man
//! pages in sections 1 and 8 yield at least one option.

use vergence_options::{Source, help, man};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--coverage") {
        return coverage();
    }
    let path_var = std::env::var("PATH").unwrap_or_default();
    for name in &args {
        let mut found = man::find(name).and_then(|p| man::read(&p)).unwrap_or_default();
        if found.opts.is_empty()
            && let Some(prog) = vergence_options::which(name, &path_var)
            && help::may_run(&prog)
            && let Some(text) = help::run(&prog)
        {
            found.opts = help::parse(&text);
            found.source = Source::Help;
        }
        println!("{name}: {:?}, {} options, {} subcommands", found.source, found.opts.len(), found.subcommands.len());
        for o in &found.opts {
            let arg =
                o.arg.as_ref().map(|a| format!(" {}{} ({:?})", a.name, if a.optional { "?" } else { "" }, a.kind));
            println!("  {}{}  {}", o.names.join(", "), arg.unwrap_or_default(), o.about);
        }
        for (w, about) in &found.subcommands {
            println!("  [{w}]  {about}");
        }
    }
}

fn coverage() {
    let mut pages = 0;
    let mut with = 0;
    let mut without = Vec::new();
    let mut no_heading = 0;
    for dir in man::manpath() {
        for section in ["man1", "man8"] {
            let Ok(entries) = std::fs::read_dir(dir.join(section)) else { continue };
            for e in entries.flatten() {
                pages += 1;
                match man::read(&e.path()) {
                    Some(o) if !o.opts.is_empty() || !o.subcommands.is_empty() => with += 1,
                    // Missed only if the page has a heading for options.
                    _ if has_options_heading(&e.path()) => without.push(e.file_name().to_string_lossy().into_owned()),
                    _ => no_heading += 1,
                }
            }
        }
    }
    without.sort();
    println!(
        "{with} of {pages} pages ({:.0}%) yield options or subcommands",
        with as f64 * 100.0 / pages.max(1) as f64
    );
    println!(
        "of the rest, {no_heading} have no OPTIONS heading; {} do: {:.0}% of pages with options read",
        without.len(),
        with as f64 * 100.0 / (with + without.len()).max(1) as f64
    );
    println!("missed, first 80: {}", without.iter().take(80).cloned().collect::<Vec<_>>().join(" "));
}

fn has_options_heading(page: &std::path::Path) -> bool {
    let text = String::from_utf8_lossy(&std::fs::read(page).unwrap_or_default()).into_owned();
    text.lines().any(|l| {
        let l = l.trim_start_matches(['.']).trim_start_matches("SH").trim_start_matches("Sh").trim().trim_matches('"');
        l.to_ascii_uppercase().contains("OPTION") && (l.len() < 40)
    })
}
