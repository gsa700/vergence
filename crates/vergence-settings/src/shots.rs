// Settings > Screen Capture (screenshots milestone 1, step 8;
// recording milestone 1, step 7): desktop.toml [screenshots], which the
// server's capture.rs reads at each capture, and [recording], which its
// recording.rs reads at each start; and the programs allowed to take
// screenshots through the desktop portal
// (~/.local/state/vergence/screenshot-programs, which the server reads at
// each request, so taking one back here holds at once).
//
// What a recording's format becomes on this computer is asked of the
// recording helper itself (`vergence-record --which`), on a thread when
// the page opens: it tries the encoders, which takes a moment.

use super::*;

/// The folders offered for recordings, with their names.
const RECORD_FOLDERS: [(&str, &str); 3] = [
    ("Videos \u{203a} Screen Recordings", "~/Videos/Screen Recordings"),
    ("Desktop", "~/Desktop"),
    ("Downloads \u{203a} Screen Recordings", "~/Downloads/Screen Recordings"),
];

/// The folders offered, with their names.
const FOLDERS: [(&str, &str); 3] = [
    ("Pictures \u{203a} Screenshots", "~/Pictures/Screenshots"),
    ("Desktop", "~/Desktop"),
    ("Downloads \u{203a} Screenshots", "~/Downloads/Screenshots"),
];

#[derive(Debug, Clone)]
pub enum ShotsMsg {
    EveryScreen(bool),
    Folder(usize),
    PerDay(bool),
    Thumbnail(bool),
    /// The camera's shutter heard with each one.
    Sound(bool),
    /// Take a program's permission back (its executable); empty: all.
    TakeBack(String),
    /// A recording's formats: the most compatible (H.264) or not.
    Compatible(bool),
    RecordFolder(usize),
    /// What the recording helper said it would use: best, then compatible.
    Which(Option<(String, String)>),
}

/// The recording helper, as the server finds it: beside Settings (a
/// checkout's target/), else PREFIX/libexec/vergence, else /usr/local's.
fn record_helper() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("vergence-record"),
        dir.parent()?.join("libexec/vergence/vergence-record"),
        std::path::PathBuf::from("/usr/local/libexec/vergence/vergence-record"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// `best vah265lpenc HEVC hardware mp4` in words: "HEVC on the graphics
/// chip (.mp4)"; none if the line says none or is not understood.
pub fn which_words(line: &str) -> Option<String> {
    let f: Vec<&str> = line.split_whitespace().collect();
    let [_, _, codec, how, ext] = f[..] else { return None };
    let how = if how == "hardware" { "on the graphics chip" } else { "in software" };
    Some(format!("{codec} {how} (.{ext})"))
}

/// Ask the helper on a thread; the answer comes back as a message.
pub fn fetch_which(mail: Mail) {
    std::thread::spawn(move || {
        let out = record_helper()
            .and_then(|h| {
                std::process::Command::new(h).arg("--which").stderr(std::process::Stdio::null()).output().ok()
            })
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let get = |word: &str| out.lines().find(|l| l.starts_with(word)).and_then(which_words);
        let answer = match (get("best "), get("compatible ")) {
            (Some(b), Some(c)) => Some((b, c)),
            _ => None,
        };
        mail.send(Message::Shots(ShotsMsg::Which(answer)));
    });
}

fn table(d: &toml::Table) -> Option<&toml::Table> {
    d.get("screenshots").and_then(|m| m.as_table())
}

fn flag(d: &toml::Table, key: &str, default: bool) -> bool {
    table(d).and_then(|t| t.get(key)).and_then(|v| v.as_bool()).unwrap_or(default)
}

fn grants_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state")))?;
    Some(base.join("vergence/screenshot-programs"))
}

/// The programs allowed: (executable, name), as the server keeps them.
pub fn read_grants() -> Vec<(String, String)> {
    let text = grants_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let mut v: Vec<(String, String)> = text
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            match (f.next(), f.next(), f.next()) {
                (Some("allow"), Some(p), name) if p.starts_with('/') => {
                    Some((p.to_string(), name.unwrap_or("").to_string()))
                }
                _ => None,
            }
        })
        .collect();
    v.sort();
    v
}

fn write_grants(g: &[(String, String)]) {
    let Some(p) = grants_path() else { return };
    let text: String = g.iter().map(|(p, n)| format!("allow\t{p}\t{n}\n")).collect();
    let _ = vergence_config::write_private(&p, text.as_bytes());
}

impl App {
    pub fn shots_message(&mut self, m: ShotsMsg) {
        if let ShotsMsg::TakeBack(program) = m {
            let kept: Vec<(String, String)> = if program.is_empty() {
                Vec::new()
            } else {
                read_grants().into_iter().filter(|(p, _)| *p != program).collect()
            };
            write_grants(&kept);
            self.shot_grants = kept;
            return;
        }
        if let ShotsMsg::Which(w) = m {
            self.record_which = Some(w);
            return;
        }
        if let ShotsMsg::Compatible(on) = m {
            self.save_table("recording", |t| {
                t.insert("formats".into(), (if on { "compatible" } else { "best" }).into());
            });
            return;
        }
        if let ShotsMsg::RecordFolder(i) = m {
            if let Some((_, f)) = RECORD_FOLDERS.get(i) {
                let f = (*f).to_string();
                self.save_table("recording", |t| {
                    t.insert("folder".into(), f.into());
                });
            }
            return;
        }
        self.save_table("screenshots", |t| match m {
            ShotsMsg::EveryScreen(on) => {
                t.insert("every-screen".into(), on.into());
            }
            ShotsMsg::Folder(i) => {
                if let Some((_, f)) = FOLDERS.get(i) {
                    t.insert("folder".into(), (*f).into());
                }
            }
            ShotsMsg::PerDay(on) => {
                t.insert("per-day".into(), on.into());
            }
            ShotsMsg::Thumbnail(on) => {
                t.insert("thumbnail".into(), on.into());
            }
            ShotsMsg::Sound(on) => {
                t.insert("sound".into(), on.into());
            }
            ShotsMsg::TakeBack(_) | ShotsMsg::Which(_) | ShotsMsg::Compatible(_) | ShotsMsg::RecordFolder(_) => {}
        });
    }

    pub fn screenshots_page(&self) -> Element<Message> {
        let d = &self.desktop;
        let folder =
            table(d).and_then(|t| t.get("folder")).and_then(|v| v.as_str()).unwrap_or("~/Pictures/Screenshots");
        let mut names: Vec<String> = FOLDERS.iter().map(|(n, _)| n.to_string()).collect();
        let at = match FOLDERS.iter().position(|(_, f)| *f == folder) {
            Some(i) => i,
            None => {
                // Set by hand: shown as it is, kept until another is picked.
                names.push(folder.to_string());
                names.len() - 1
            }
        };
        let every = flag(d, "every-screen", false);
        let programs: Vec<Element<Message>> = if self.shot_grants.is_empty() {
            vec![
                label(
                    "None yet. A program that asks (Firefox's screenshots, OBS, a color picker) is asked about first.",
                )
                .size(12.0)
                .dim()
                .wrap()
                .width(Length::FILL),
            ]
        } else {
            let mut rows: Vec<Element<Message>> = self
                .shot_grants
                .iter()
                .map(|(p, n)| {
                    let shown = if n.is_empty() { p.rsplit('/').next().unwrap_or(p).to_string() } else { n.clone() };
                    setting(
                        &shown,
                        p,
                        button(label("Take back"))
                            .on_press(Message::Shots(ShotsMsg::TakeBack(p.clone())))
                            .name(format!("Take back {shown}'s screenshots")),
                    )
                })
                .collect();
            rows.push(setting(
                "",
                "Each asks again the next time.",
                button(label("Take back all"))
                    .on_press(Message::Shots(ShotsMsg::TakeBack(String::new())))
                    .name("Take back every program's screenshots"),
            ));
            rows
        };
        let rec = d.get("recording").and_then(|m| m.as_table());
        let compatible = rec.and_then(|t| t.get("formats")).and_then(|v| v.as_str()) == Some("compatible");
        let rec_folder =
            rec.and_then(|t| t.get("folder")).and_then(|v| v.as_str()).unwrap_or("~/Videos/Screen Recordings");
        let mut rec_names: Vec<String> = RECORD_FOLDERS.iter().map(|(n, _)| n.to_string()).collect();
        let rec_at = match RECORD_FOLDERS.iter().position(|(_, f)| *f == rec_folder) {
            Some(i) => i,
            None => {
                rec_names.push(rec_folder.to_string());
                rec_names.len() - 1
            }
        };
        // What the choice becomes here, once the helper has said.
        let here = match &self.record_which {
            None => "Here: checking what this computer can encode\u{2026}".to_string(),
            Some(None) => "Here: no encoder found; install GStreamer's plugins to record.".to_string(),
            Some(Some((best, compat))) => format!("Here: {}.", if compatible { compat } else { best }),
        };
        let recording = vec![
            setting(
                "Format",
                &format!(
                    "Best available makes smaller files where the graphics chip encodes HEVC or VP9; Most compatible is always H.264, which every phone, computer and site plays. {here}"
                ),
                choice(vec!["Best available".into(), "Most compatible".into()], Some(compatible as usize), |i| {
                    Message::Shots(ShotsMsg::Compatible(i == 1))
                })
                .width(Length::Fixed(220.0))
                .name("Recording format"),
            ),
            setting(
                "Save recordings to",
                "A folder for each day inside it.",
                choice(rec_names, Some(rec_at), |i| Message::Shots(ShotsMsg::RecordFolder(i)))
                    .width(Length::Fixed(220.0))
                    .name("Save recordings to"),
            ),
        ];
        self.page_layout(
            "Screen Capture",
            "Super+Shift+3 takes the screen, Super+Shift+4 an area (Space: a window), Super+Shift+5 opens the bar, where recordings start too; add Ctrl to copy to the clipboard instead. The Screenshot app opens the bar too.",
            vec![
                self.group(None, vec![
                    setting("Super+Shift+3 takes", "The screen the pointer is on, or every screen, each in a file of its own.", choice(vec!["The screen under the pointer".into(), "Every screen".into()], Some(every as usize), |i| Message::Shots(ShotsMsg::EveryScreen(i == 1))).width(Length::Fixed(220.0)).name("Super+Shift+3 takes")),
                    setting("Save to", "Where screenshots go.", choice(names, Some(at), |i| Message::Shots(ShotsMsg::Folder(i))).width(Length::Fixed(220.0)).name("Save screenshots to")),
                    setting("A folder for each day", "Inside it, named by the date (2026-11-21).", switch(flag(d, "per-day", true), |on| Message::Shots(ShotsMsg::PerDay(on))).name("A folder for each day")),
                    setting("Show the thumbnail", "A small picture of each screenshot at the bottom right: click to open it, drag it into an app, flick it away.", switch(flag(d, "thumbnail", true), |on| Message::Shots(ShotsMsg::Thumbnail(on))).name("Show the thumbnail")),
                    setting("Play the camera's sound", "A shutter's click with each screenshot you take. Not while Do Not Disturb is on.", switch(flag(d, "sound", true), |on| Message::Shots(ShotsMsg::Sound(on))).name("Play the camera's sound")),
                ]),
                self.group(Some("Recording"), recording),
                self.group(Some("Programs that may take screenshots"), programs),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::which_words;

    #[test]
    fn the_helpers_line_is_said_in_words() {
        assert_eq!(
            which_words("best vah265lpenc HEVC hardware mp4").as_deref(),
            Some("HEVC on the graphics chip (.mp4)")
        );
        assert_eq!(
            which_words("compatible openh264enc H.264 software mp4").as_deref(),
            Some("H.264 in software (.mp4)")
        );
        assert_eq!(which_words("best none"), None);
        assert_eq!(which_words(""), None);
    }
}
