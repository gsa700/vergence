//! An application's own rows in its Dock icon's menu: a small file each, written
//! by the application and read by the server when the menu opens, so that they are
//! there with the application closed.
//!
//! A row is a name and an argument, never a command: the server starts that
//! application, by its own desktop entry, with the argument, as it does with a
//! file dropped on its icon.

use std::path::PathBuf;

/// The most rows, and the longest name and argument.
pub const MOST: usize = 10;
const NAME: usize = 100;
const ARG: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub arg: String,
}

/// The file of `app`, a desktop entry's id with or without its ending.
pub fn path(app: &str) -> Option<PathBuf> {
    let app = app.strip_suffix(".desktop").unwrap_or(app);
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    if app.is_empty() || app.starts_with('.') || !app.chars().all(plain) {
        return None;
    }
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("vergence/dock").join(app))
}

/// Rows as the file has them: a line each, the name and the argument with a tab
/// between.
pub fn text(rows: &[Row]) -> String {
    rows.iter().filter(|r| good(r)).take(MOST).map(|r| format!("{}\t{}\n", r.name, r.arg)).collect()
}

/// A row that is not one is left out. (An argument is never an option.)
fn good(r: &Row) -> bool {
    let line = |s: &str, most: usize| !s.trim().is_empty() && s.len() <= most && !s.chars().any(char::is_control);
    line(&r.name, NAME) && line(&r.arg, ARG) && !r.arg.starts_with('-')
}

pub fn parse(text: &str) -> Vec<Row> {
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(name, arg)| Row { name: name.into(), arg: arg.into() })
        .filter(good)
        .take(MOST)
        .collect()
}

/// The rows `app` has now.
pub fn read(app: &str) -> Vec<Row> {
    let bytes = path(app).and_then(|p| crate::read_regular(&p, 64 * 1024).ok());
    bytes.and_then(|b| String::from_utf8(b).ok()).map(|t| parse(&t)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, arg: &str) -> Row {
        Row { name: name.into(), arg: arg.into() }
    }

    #[test]
    fn what_is_written_is_read() {
        let rows = vec![row("kepler", "vergence-remote:kepler"), row("Notes, new", "/a file/b.txt")];
        assert_eq!(parse(&text(&rows)), rows);
        let many: Vec<Row> = (0..30).map(|i| row(&format!("n{i}"), "x")).collect();
        assert_eq!(parse(&text(&many)), many[..MOST]);
    }

    #[test]
    fn bad_rows_are_left_out() {
        let long = "x".repeat(2000);
        let bad = format!(
            "no tab\n\tno name\nno argument\t\noption\t--command\nbell\u{7}\tx\ntwo\ttabs\tx\n{long}\tx\nx\t{long}\nok\tfine\n"
        );
        assert_eq!(parse(&bad), [row("ok", "fine")]);
        assert_eq!(text(&[row("a\nb", "x"), row("a", "-x"), row("ok", "fine")]), "ok\tfine\n");
    }

    #[test]
    fn an_application_s_file_is_in_its_folder() {
        for bad in ["", ".", "..", "../x", "a/b", ".desktop"] {
            assert_eq!(path(bad), None, "{bad}");
        }
        assert_eq!(path("vergence-calc.desktop"), path("vergence-calc"));
    }
}
