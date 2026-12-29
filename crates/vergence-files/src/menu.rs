//! What a chosen item's menu holds: a blend of macOS's, Windows' and the
//! Linux file managers'.
//!
//! - Only what applies is listed (macOS). The verbs everyone knows (Cut,
//!   Copy, Rename, Move to the Trash) stay, faint, when they cannot be done
//!   here; every other line is absent when it is not for what is chosen.
//! - The order is always the same: open it, move it about, change it, make
//!   something of it, the keyboard person's lines, and Properties last
//!   (Windows).
//! - Copy Path, Open in Terminal and Make Link are one press away, in a
//!   group of their own (the Linux file managers).

use vergence_ui::MenuLine;

use crate::cmd;

/// What is chosen, as its menu needs to know it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Chosen {
    /// How many items, and how many of them are folders.
    pub count: usize,
    pub folders: usize,
    /// They are in the Trash.
    pub trash: bool,
    /// They are icons on the desktop, where a folder opens in FileView
    /// however it is opened: no tabs, and one Open.
    pub on_desktop: bool,
    /// They are shown away from their folder (search results, Recent, the desktop).
    pub results: bool,
    /// The applications for their type, when they are files of one type
    /// (empty: none is installed for it); None: no Open With.
    pub open_with: Option<Vec<String>>,
    /// One item, and it is a picture; a disk image.
    pub picture: bool,
    pub disk_image: bool,
    /// One disk image that Disks can write to a drive.
    pub writes: bool,
    /// Sound and video files and nothing else.
    pub media: bool,
    /// How many of them are archives that can be extracted.
    pub archives: usize,
    /// Files are copied or cut, to paste.
    pub clip: bool,
    /// One folder, already in the sidebar.
    pub in_sidebar: bool,
}

/// The menu's lines for what is chosen.
pub(crate) fn item_lines(c: &Chosen) -> Vec<MenuLine> {
    let one = c.count == 1;
    let folder = one && c.folders == 1;
    if c.trash {
        return vec![
            MenuLine::item(cmd::RESTORE, "Put Back", ""),
            MenuLine::item(cmd::DELETE, "Delete Forever…", "Delete"),
            MenuLine::Separator,
            MenuLine::item(cmd::INFO, "Properties", "Ctrl+I"),
        ];
    }
    // Open it.
    let mut lines = vec![MenuLine::item(cmd::OPEN, "Open", "Enter")];
    if folder && !c.on_desktop {
        lines.push(MenuLine::item(cmd::OPEN_NEW_TAB, "Open in New Tab", ""));
        lines.push(MenuLine::item(cmd::OPEN_IN_WINDOW, "Open in New Window", ""));
    }
    if let Some(apps) = &c.open_with {
        let subs: Vec<MenuLine> = if apps.is_empty() {
            vec![
                MenuLine::item(cmd::OPEN_WITH + cmd::MAX_OPEN_WITH as u32, "No applications for this type", "")
                    .enabled(false),
            ]
        } else {
            apps.iter().enumerate().map(|(i, name)| MenuLine::item(cmd::OPEN_WITH + i as u32, name, "")).collect()
        };
        lines.push(MenuLine::Sub { label: "Open With".into(), lines: subs });
    }
    if one && !folder {
        lines.push(MenuLine::item(cmd::PREVIEW, "Preview", "Space"));
    }
    if c.results && one {
        lines.push(MenuLine::item(cmd::SHOW_IN_FOLDER, "Show in Folder", ""));
    }
    // Move it about.
    lines.push(MenuLine::Separator);
    lines.push(MenuLine::item(cmd::CUT, "Cut", "Ctrl+X"));
    lines.push(MenuLine::item(cmd::COPY, "Copy", "Ctrl+C"));
    if folder && c.clip {
        lines.push(MenuLine::item(cmd::PASTE_INTO, "Paste Into Folder", ""));
    }
    lines.push(MenuLine::item(cmd::DUPLICATE, "Duplicate", "Ctrl+D"));
    // Change it.
    lines.push(MenuLine::Separator);
    lines.push(MenuLine::item(cmd::RENAME, "Rename…", "F2").enabled(one));
    lines.push(MenuLine::item(cmd::TRASH, "Move to the Trash", "Delete"));
    // Make something of it.
    lines.push(MenuLine::Separator);
    if c.archives > 0 {
        lines.push(MenuLine::item(cmd::EXTRACT_HERE, "Extract Here", ""));
        lines.push(MenuLine::item(cmd::EXTRACT_TO, "Extract To…", ""));
    }
    if c.archives < c.count {
        let label = if one { "Compress".to_string() } else { format!("Compress {} Items", c.count) };
        lines.push(MenuLine::item(cmd::COMPRESS, &label, ""));
    }
    if c.picture {
        lines.push(MenuLine::item(cmd::SET_WALLPAPER, "Set as Wallpaper", ""));
    }
    if c.media {
        lines.push(MenuLine::item(cmd::ADD_TO_QUEUE, "Add to Queue", "Shift+Enter"));
    }
    if c.disk_image {
        lines.push(MenuLine::item(cmd::MOUNT_IMAGE, "Mount Disk Image", ""));
    }
    if c.writes {
        lines.push(MenuLine::item(cmd::WRITE_IMAGE, "Write to Drive…", ""));
    }
    if folder && !c.in_sidebar {
        lines.push(MenuLine::item(cmd::ADD_TO_SIDEBAR, "Add to Sidebar", ""));
    }
    if c.count > 1 {
        lines.push(MenuLine::item(cmd::NEW_FOLDER_WITH, "New Folder with Selection", ""));
    }
    // The keyboard person's lines.
    lines.push(MenuLine::Separator);
    lines.push(MenuLine::item(cmd::COPY_PATH, "Copy Path", ""));
    if folder {
        lines.push(MenuLine::item(cmd::TERMINAL, "Open in Terminal", ""));
    }
    if one {
        lines.push(MenuLine::item(cmd::MAKE_LINK, "Make Link", ""));
    }
    lines.push(MenuLine::Separator);
    lines.push(MenuLine::item(cmd::INFO, "Properties", "Ctrl+I"));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines as words: "-" a separator, "(x)" faint, "x >" a submenu.
    fn words(c: &Chosen) -> Vec<String> {
        item_lines(c)
            .iter()
            .map(|l| match l {
                MenuLine::Item { label, enabled: true, .. } => label.clone(),
                MenuLine::Item { label, .. } => format!("({label})"),
                MenuLine::Separator => "-".into(),
                MenuLine::Sub { label, .. } => format!("{label} >"),
            })
            .collect()
    }

    #[test]
    fn a_plain_file_has_only_what_is_for_it() {
        let c = Chosen { count: 1, open_with: Some(vec!["Edit".into()]), ..Chosen::default() };
        assert_eq!(
            words(&c),
            [
                "Open",
                "Open With >",
                "Preview",
                "-",
                "Cut",
                "Copy",
                "Duplicate",
                "-",
                "Rename…",
                "Move to the Trash",
                "-",
                "Compress",
                "-",
                "Copy Path",
                "Make Link",
                "-",
                "Properties"
            ]
        );
    }

    #[test]
    fn what_a_file_is_adds_its_own_lines() {
        let picture = Chosen { count: 1, picture: true, open_with: Some(Vec::new()), ..Chosen::default() };
        assert!(words(&picture).contains(&"Set as Wallpaper".to_string()));
        let archive = Chosen { count: 1, archives: 1, ..Chosen::default() };
        let w = words(&archive);
        assert!(w.contains(&"Extract Here".to_string()) && w.contains(&"Extract To…".to_string()));
        assert!(!w.contains(&"Compress".to_string()), "an archive is extracted, not compressed again");
        let song = Chosen { count: 1, media: true, ..Chosen::default() };
        assert!(words(&song).contains(&"Add to Queue".to_string()));
        let image = Chosen { count: 1, disk_image: true, writes: true, ..Chosen::default() };
        assert!(words(&image).contains(&"Mount Disk Image".to_string()));
        assert!(words(&image).contains(&"Write to Drive…".to_string()));
        let found = Chosen { count: 1, results: true, ..Chosen::default() };
        assert!(words(&found).contains(&"Show in Folder".to_string()));
        // And none of them on a plain file.
        let plain = words(&Chosen { count: 1, ..Chosen::default() });
        for absent in [
            "Set as Wallpaper",
            "Extract Here",
            "Add to Queue",
            "Mount Disk Image",
            "Write to Drive…",
            "Show in Folder",
        ] {
            assert!(!plain.contains(&absent.to_string()), "{absent}");
        }
    }

    #[test]
    fn a_folder_opens_elsewhere_and_takes_a_paste() {
        let c = Chosen { count: 1, folders: 1, clip: true, ..Chosen::default() };
        assert_eq!(
            words(&c),
            [
                "Open",
                "Open in New Tab",
                "Open in New Window",
                "-",
                "Cut",
                "Copy",
                "Paste Into Folder",
                "Duplicate",
                "-",
                "Rename…",
                "Move to the Trash",
                "-",
                "Compress",
                "Add to Sidebar",
                "-",
                "Copy Path",
                "Open in Terminal",
                "Make Link",
                "-",
                "Properties"
            ]
        );
        let kept = Chosen { in_sidebar: true, clip: false, ..c };
        let w = words(&kept);
        assert!(!w.contains(&"Add to Sidebar".to_string()) && !w.contains(&"Paste Into Folder".to_string()));
    }

    #[test]
    fn on_the_desktop_a_folder_has_one_open() {
        let c = Chosen { count: 1, folders: 1, on_desktop: true, results: true, ..Chosen::default() };
        let w = words(&c);
        assert_eq!(w[..3], ["Open", "Show in Folder", "-"]);
        assert!(w.contains(&"Cut".to_string()) && w.contains(&"Compress".to_string()));
    }

    #[test]
    fn several_at_once() {
        let c = Chosen { count: 3, folders: 1, ..Chosen::default() };
        let w = words(&c);
        assert!(w.contains(&"(Rename…)".to_string()), "a verb everyone knows stays, faint");
        assert!(w.contains(&"Compress 3 Items".to_string()) && w.contains(&"New Folder with Selection".to_string()));
        for absent in ["Preview", "Open in New Tab", "Make Link", "Open in Terminal", "Add to Sidebar"] {
            assert!(!w.contains(&absent.to_string()), "{absent}");
        }
        assert_eq!(w.last().map(String::as_str), Some("Properties"), "always last");
    }

    #[test]
    fn in_the_trash() {
        let c = Chosen { count: 2, trash: true, ..Chosen::default() };
        assert_eq!(words(&c), ["Put Back", "Delete Forever…", "-", "Properties"]);
    }
}
