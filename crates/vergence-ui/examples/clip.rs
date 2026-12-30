//! A window that copies and pastes files, for the display suite
//! (338-remote-clipboard): `clip FOLDER`. The keys, in it:
//!
//!   t, i   FOLDER/copy.txt is copied, as text; FOLDER/copy.png, as a picture
//!   s, r   copy.txt is copied as a secret; the same, two seconds from now
//!   d      other text is copied, and at once copy.txt as a secret
//!   v, p   the clipboard's text pasted to FOLDER/pasted.txt; its picture to
//!          FOLDER/pasted.png (each whole once it is there; empty: nothing came)
//!
//! FOLDER/kinds names what is on the clipboard, a line for each kind.

use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use vergence_scene::{Color, Rect, Scene};
use vergence_text::Fonts;
use vergence_ui::{App, Frame, Input, Window};

struct Clip {
    dir: PathBuf,
    copied: &'static str,
}

const TEXT: &str = "text/plain;charset=utf-8";
const PICTURE: &str = "image/png";

/// Whole under its name, or not there.
fn put(path: &Path, bytes: &[u8]) {
    let part = path.with_extension("part");
    std::fs::write(&part, bytes).and_then(|_| std::fs::rename(&part, path)).expect("written");
}

impl App for Clip {
    fn title(&self) -> String {
        "Clip".into()
    }

    fn app_id(&self) -> String {
        "clip".into()
    }

    fn scene(&mut self, frame: &Frame, _: &mut Fonts) -> Scene {
        let mut s = Scene::new(frame.width, frame.height);
        s.fill(Rect::new(0.0, 0.0, frame.width, frame.height), Color::rgb(60, 90, 120));
        s
    }

    fn input(&mut self, input: &Input, window: &mut Window) {
        let Input::Key { text: Some(t), pressed: true, .. } = input else { return };
        match t.as_str() {
            "t" => {
                self.copied = "copy.txt";
                window.offer(vec![TEXT.into(), "text/plain".into()]);
            }
            "i" => {
                self.copied = "copy.png";
                window.offer(vec![PICTURE.into()]);
            }
            "s" => window.copy_secret(&std::fs::read_to_string(self.dir.join("copy.txt")).unwrap_or_default()),
            "r" => window.wake_after(1, std::time::Duration::from_secs(2)),
            "d" => {
                window.copy("something before it");
                window.copy_secret(&std::fs::read_to_string(self.dir.join("copy.txt")).unwrap_or_default());
            }
            "v" => window.paste_as(TEXT),
            "p" => window.paste_as(PICTURE),
            _ => {}
        }
    }

    fn timer(&mut self, _: u64, window: &mut Window) {
        window.copy_secret("refused, if another window has the keyboard");
    }

    fn clipboard(&mut self, kinds: &[String], _: &mut Window) {
        put(&self.dir.join("kinds"), format!("{}\n", kinds.join("\n")).as_bytes());
    }

    fn clipboard_wanted(&mut self, _: &str, pipe: OwnedFd, _: &mut Window) {
        let from = self.dir.join(self.copied);
        std::thread::spawn(move || {
            let bytes = std::fs::read(from).unwrap_or_default();
            let _ = std::fs::File::from(pipe).write_all(&bytes);
        });
    }

    fn clipboard_data(&mut self, kind: &str, pipe: Option<OwnedFd>, _: &mut Window) {
        let to = self.dir.join(if kind == PICTURE { "pasted.png" } else { "pasted.txt" });
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(p) = pipe {
                let _ = std::fs::File::from(p).read_to_end(&mut bytes);
            }
            put(&to, &bytes);
        });
    }
}

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("a folder"));
    vergence_ui::run(&mut Clip { dir, copied: "copy.txt" }, (360, 240)).expect("a window");
}
