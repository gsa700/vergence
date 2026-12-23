//! How wide the panels of the lookup and art windows were pulled, kept for
//! the next time one opens: `name=points` lines beside the session file.

use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    vergence_widgets::session::state_dir().map(|d| d.join("marginal/panes"))
}

fn read() -> String {
    path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
}

/// The panel's kept width, within its limits; its own when none is kept.
pub fn load(name: &str, own: f32, limits: (f32, f32)) -> f32 {
    find(&read(), name).map_or(own, |v| super::width(v, own, limits))
}

pub fn save(name: &str, width: f32) {
    let Some(path) = path() else { return };
    if let Err(e) = vergence_widgets::session::write_private(&path, &with(&read(), name, width)) {
        eprintln!("vergence-marginal: a panel's width could not be kept: {e}");
    }
}

fn find<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v)
}

/// The text with `name`'s line changed, or added.
fn with(text: &str, name: &str, width: f32) -> String {
    let mut out: String =
        text.lines().filter(|l| l.split_once('=').is_some_and(|(k, _)| k != name)).map(|l| format!("{l}\n")).collect();
    out.push_str(&format!("{name}={width}\n"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_width_is_changed_and_the_others_stay() {
        let t = with(&with("", "art", 420.0), "releases", 300.0);
        let t = with(&t, "art", 500.0);
        assert_eq!((find(&t, "art"), find(&t, "releases")), (Some("500"), Some("300")));
        assert_eq!(t.lines().count(), 2);
        assert_eq!(find(&t, "other"), None);
    }
}
