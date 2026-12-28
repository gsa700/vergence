//! The machine list (remote milestone 1, step 4; question 3: our own list,
//! with the hosts of `~/.ssh/config` offered when adding one). Saved in
//! `~/.config/vergence/remote-machines`, one SSH destination a line (as
//! `ssh` takes it: a name from the ssh config, `user@host`, an address).
//! Choosing one opens its window; each machine is a window of its own.
//!
//! Beside each, the size of the desktop there when that computer has no
//! monitor in use: the window's, or a fixed one (it "looks like" that size, in
//! a window of any), and that one's picture: sharp, with the window's own
//! pixels, or light, which is less work for a small computer and for a slow
//! connection. In files of their own, `remote-desktops` ("HOST 1920x1080" a
//! line) and `remote-light` ("HOST on"), which older versions of this program
//! do not read and so do not lose.

use std::path::PathBuf;

use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Program, Theme, Window, button, choice, column, field, label, panel,
    row, rule, scroll, space,
};

const APP_ID: &str = "vergence-remote-viewer";

#[derive(Debug, Clone)]
pub enum Msg {
    Open(String),
    Remove(String),
    Typed(String),
    Add,
    Offer(String),
    /// A computer's desktop size: its place in [`SIZES`], after "the window's".
    Desktop(String, usize),
    /// Its picture: sharp or light, by its place in [`PICTURES`].
    Picture(String, usize),
}

/// The fixed desktop sizes offered.
const SIZES: &[(u32, u32)] = &[(1280, 720), (1600, 900), (1920, 1080), (2560, 1440)];

/// How a fixed size is drawn.
const PICTURES: &[&str] = &["Sharp", "Light"];

pub struct Machines {
    list: Vec<String>,
    /// The desktop sizes chosen, by computer.
    desktops: Vec<(String, (u32, u32))>,
    /// Whether the picture is light, where that was chosen.
    light: Vec<(String, bool)>,
    typed: String,
    /// Hosts from ~/.ssh/config not on the list yet.
    offered: Vec<String>,
    notice: Option<String>,
}

fn list_path() -> Option<PathBuf> {
    config_file("remote-machines")
}

/// The desktop sizes chosen (`remote-desktops`), by computer.
fn desktops() -> Vec<(String, (u32, u32))> {
    config_file("remote-desktops")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| {
            t.lines()
                .filter_map(|l| {
                    let (host, size) = l.trim().split_once(' ')?;
                    Some((host.to_string(), vergence_remote::desktop_size(size)?)).filter(|(h, _)| sane(h))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The desktop size chosen for `host`, if it is not to follow the window.
pub fn desktop_of(host: &str) -> Option<(u32, u32)> {
    desktops().into_iter().find(|(h, _)| h == host).map(|(_, size)| size)
}

/// Whether the picture of a size chosen for `host` is to be light.
pub fn light_of(host: &str) -> bool {
    chosen(LIGHT, host).unwrap_or(false)
}

/// Whether `host`'s sound is to be heard here, as last chosen in its window.
pub fn sound_of(host: &str) -> Option<bool> {
    chosen(SOUND, host)
}

pub fn keep_sound(host: &str, on: bool) {
    keep_choice(SOUND, host, on);
}

/// Whether the clipboard is shared with `host`: as last chosen in its window,
/// else with a computer on the list, and with no other (the person may be at
/// someone else's computer, where nothing is to be left behind).
pub fn clipboard_of(host: &str) -> bool {
    chosen(CLIPBOARD, host).unwrap_or_else(|| list().iter().any(|h| h == host))
}

/// Kept for a computer on the list only.
pub fn keep_clipboard(host: &str, on: bool) {
    if list().iter().any(|h| h == host) {
        keep_choice(CLIPBOARD, host, on);
    }
}

/// What was chosen in the list and in the computers' windows, a file for each switch:
/// "HOST on" or "HOST off" a line.
const SOUND: &str = "remote-sound";
const CLIPBOARD: &str = "remote-clipboard";
const LIGHT: &str = "remote-light";

fn chosen(file: &str, host: &str) -> Option<bool> {
    choices(file).into_iter().find(|(h, _)| h == host).map(|(_, on)| on)
}

fn keep_choice(file: &str, host: &str, on: bool) {
    let mut all = choices(file);
    all.retain(|(h, _)| h != host);
    all.push((host.to_string(), on));
    write_choices(file, &all);
}

fn choices(file: &str) -> Vec<(String, bool)> {
    let text = config_file(file).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let line = |l: &str| {
        let (host, on) = l.trim().split_once(' ')?;
        let on = match on {
            "on" => true,
            "off" => false,
            _ => return None,
        };
        sane(host).then(|| (host.to_string(), on))
    };
    text.lines().filter_map(line).collect()
}

fn write_choices(file: &str, all: &[(String, bool)]) {
    let Some(p) = config_file(file) else { return };
    let text: String = all.iter().map(|(h, on)| format!("{h} {}\n", if *on { "on" } else { "off" })).collect();
    if let Err(e) = vergence_widgets::session::write_private(&p, &text) {
        eprintln!("vergence-remote-viewer: {}: {e}", p.display());
    }
}

/// The computers on the list.
fn list() -> Vec<String> {
    list_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| t.lines().map(str::trim).filter(|l| sane(l)).map(str::to_string).collect())
        .unwrap_or_default()
}

fn config_file(name: &str) -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(config.join("vergence").join(name))
}

/// The hosts named in ~/.ssh/config (`Host` lines), patterns left out.
fn ssh_hosts() -> Vec<String> {
    let Some(home) = std::env::var_os("HOME") else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(PathBuf::from(home).join(".ssh/config")) else { return Vec::new() };
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Host ").or_else(|| line.strip_prefix("host ")) else { continue };
        for h in rest.split_whitespace() {
            if !h.contains(['*', '?', '!']) && !out.iter().any(|o| o == h) {
                out.push(h.to_string());
            }
        }
    }
    out
}

/// An SSH destination worth keeping: no spaces, no option-like start, no
/// shell's characters (it goes to ssh after `--`, never to a shell).
fn sane(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 255
        && !host.starts_with('-')
        && host.chars().all(|c| c.is_ascii_alphanumeric() || "@.-_:[]".contains(c))
}

impl Machines {
    pub fn new() -> Machines {
        let mut m = Machines {
            list: list(),
            desktops: desktops(),
            light: choices(LIGHT),
            typed: String::new(),
            offered: Vec::new(),
            notice: None,
        };
        m.offer();
        m
    }

    fn offer(&mut self) {
        self.offered = ssh_hosts().into_iter().filter(|h| sane(h) && !self.list.contains(h)).collect();
    }

    fn save(&mut self) {
        let Some(p) = list_path() else { return };
        let text: String = self.list.iter().map(|h| format!("{h}\n")).collect();
        if let Err(e) = vergence_widgets::session::write_private(&p, &text) {
            self.notice = Some(format!("The list could not be saved: {e}"));
        }
    }

    fn save_desktops(&mut self) {
        let Some(p) = config_file("remote-desktops") else { return };
        let text: String = self.desktops.iter().map(|(h, (w, t))| format!("{h} {w}x{t}\n")).collect();
        if let Err(e) = vergence_widgets::session::write_private(&p, &text) {
            self.notice = Some(format!("The desktop size could not be saved: {e}"));
        }
    }

    /// The desktop sizes to choose from for `host`, and which is chosen: one
    /// written into the file by hand is on its list too.
    fn sizes(&self, host: &str) -> (Vec<(u32, u32)>, usize) {
        let mut sizes = SIZES.to_vec();
        let chosen = self.desktops.iter().find(|(h, _)| h == host).map(|(_, s)| *s);
        let at = chosen.map_or(0, |c| {
            sizes.iter().position(|s| *s == c).unwrap_or_else(|| {
                sizes.push(c);
                sizes.len() - 1
            }) + 1
        });
        (sizes, at)
    }

    fn add(&mut self, host: &str) {
        let host = host.trim();
        if !sane(host) {
            self.notice = Some("That is not a name ssh takes (a host, user@host or an address).".into());
            return;
        }
        if !self.list.iter().any(|h| h == host) {
            self.list.push(host.to_string());
            self.save();
        }
        self.notice = None;
        self.offer();
    }
}

impl Program for Machines {
    type Message = Msg;

    fn title(&self) -> String {
        "Vergence Remote".into()
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        let mut items: Vec<Element<Msg>> = vec![
            label("Use another Vergence computer as if you were sitting at it, over SSH with your own keys.")
                .size(12.0)
                .dim()
                .wrap()
                .width(Length::FILL),
        ];
        if self.list.is_empty() {
            items.push(label("No computers yet: add one below.").size(13.0).width(Length::FILL));
        } else {
            // The computers in one card, as the other tools' lists are.
            let mut rows: Vec<Element<Msg>> = Vec::new();
            for (i, h) in self.list.iter().enumerate() {
                let (sizes, at) = self.sizes(h);
                let names = std::iter::once("Follow the window".to_string())
                    .chain(sizes.iter().map(|(w, t)| format!("Looks like {w} × {t}")))
                    .collect();
                let light = self.light.iter().any(|(l, on)| l == h && *on);
                let (host, of) = (h.clone(), h.clone());
                // (The window's own size is always drawn with its pixels.)
                let picture = (at > 0).then(|| {
                    choice(PICTURES.iter().map(|p| p.to_string()).collect(), Some(light as usize), move |i| {
                        Msg::Picture(of.clone(), i)
                    })
                    .width(Length::Fixed(80.0))
                    .name(format!("Picture of {h}"))
                });
                if i > 0 {
                    rows.push(rule());
                }
                // The computer, and under it how its desktop is to be.
                rows.push(
                    row(vec![
                        button(label(h.clone()).mono().width(Length::FILL))
                            .look(ButtonLook::Plain)
                            .padding(Padding::hv(8.0, 10.0))
                            .on_press(Msg::Open(h.clone()))
                            .width(Length::FILL)
                            .name(format!("Open {h}")),
                        button(label("Remove").size(12.0))
                            .padding(Padding::hv(3.0, 10.0))
                            .on_press(Msg::Remove(h.clone()))
                            .name(format!("Remove {h}")),
                    ])
                    .spacing(6.0)
                    .align(Align::Center)
                    .width(Length::FILL),
                );
                let mut choices = vec![
                    choice(names, Some(at), move |i| Msg::Desktop(host.clone(), i))
                        .width(Length::Fixed(190.0))
                        .name(format!("Desktop size on {h}")),
                ];
                choices.extend(picture);
                rows.push(
                    panel(row(choices).spacing(6.0).align(Align::Center))
                        .padding(Padding { top: 0.0, bottom: 6.0, left: 10.0, right: 10.0 })
                        .width(Length::FILL),
                );
            }
            items.push(
                panel(column(rows).width(Length::FILL)).color(t.card).radius(8.0).padding(4.0).width(Length::FILL),
            );
        }
        if !self.list.is_empty() {
            items.push(
                label(
                    "The size is for a computer with no monitor in use. With a fixed one, a larger window makes \
                     everything larger, not the desktop roomier. A light picture is softer, and easier on a small \
                     computer or a slow connection.",
                )
                .size(11.0)
                .dim()
                .wrap()
                .width(Length::FILL),
            );
        }
        items.push(space().height(Length::Fixed(6.0)));
        items.push(label("Add a computer").size(12.0).weight(600).dim());
        items.push(
            row(vec![
                field(self.typed.clone(), Msg::Typed)
                    .placeholder("A name, user@name or an address")
                    .on_submit(Msg::Add)
                    .width(Length::FILL)
                    .name("Computer"),
                button(label("Add")).look(ButtonLook::Accent).padding(Padding::hv(4.0, 12.0)).on_press(Msg::Add),
            ])
            .spacing(6.0)
            .align(Align::Center)
            .width(Length::FILL),
        );
        if !self.offered.is_empty() {
            items.push(label("From your SSH settings:").size(11.0).dim());
            let offers: Vec<Element<Msg>> = self
                .offered
                .iter()
                .take(12)
                .map(|h| {
                    button(label(format!("+ {h}")).size(12.0))
                        .look(ButtonLook::Plain)
                        .padding(Padding::hv(3.0, 8.0))
                        .on_press(Msg::Offer(h.clone()))
                        .name(format!("Add {h}"))
                })
                .collect();
            items.push(column(offers).spacing(2.0));
        }
        if let Some(n) = &self.notice {
            items.push(label(n.clone()).size(12.0).color(t.accent).wrap().width(Length::FILL));
        }
        // The margins as the other tools have them: a panel's padding, the
        // bar's height above (t.top).
        panel(scroll(column(items).spacing(8.0).width(Length::FILL)))
            .padding(Padding { top: 14.0 + t.top, bottom: 14.0, left: 14.0, right: 14.0 })
            .radius(0.0)
            .width(Length::FILL)
            .height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        match m {
            Msg::Open(host) => window.open_window(Box::new(crate::session::Viewer::new(&host))),
            Msg::Remove(host) => {
                self.list.retain(|h| *h != host);
                self.save();
                self.desktops = desktops();
                if self.desktops.iter().any(|(h, _)| *h == host) {
                    self.desktops.retain(|(h, _)| *h != host);
                    self.save_desktops();
                }
                for file in [SOUND, CLIPBOARD, LIGHT] {
                    let mut kept = choices(file);
                    if kept.iter().any(|(h, _)| *h == host) {
                        kept.retain(|(h, _)| *h != host);
                        write_choices(file, &kept);
                    }
                }
                self.light = choices(LIGHT);
                self.offer();
            }
            Msg::Typed(s) => self.typed = s,
            Msg::Add => {
                let t = std::mem::take(&mut self.typed);
                self.add(&t);
            }
            Msg::Offer(h) => self.add(&h),
            Msg::Desktop(host, i) => {
                let size = i.checked_sub(1).and_then(|i| self.sizes(&host).0.get(i).copied());
                // From the file: another list's window may have changed it.
                self.desktops = desktops();
                self.desktops.retain(|(h, _)| *h != host);
                self.desktops.extend(size.map(|s| (host.clone(), s)));
                self.notice = Some(format!("The size applies the next time you open {host}."));
                self.save_desktops();
            }
            Msg::Picture(host, i) => {
                keep_choice(LIGHT, &host, i == 1);
                self.light = choices(LIGHT);
                self.notice = Some(format!("The picture changes the next time you open {host}."));
            }
        }
    }
}
