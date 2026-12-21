// The VPN page: the WireGuard tunnels this computer keeps, each with its switch.
//
// VPN milestone 1, step 3. The tunnels are vdm's (vergence-dm's vpn.rs): it
// keeps their settings, root's alone, and brings them up and down for
// anyone with a session at the machine; adding and removing one is an
// administrator's, at the elevation prompt. This page only asks: nothing
// here holds a key or touches the network.
//
// "Add a VPN…" opens the file dialog on a WireGuard settings file (the
// `.conf` a server or a provider hands out). The page reads it first, as the
// person, and says what it found (where it goes, what it would carry, or why
// it is not taken: a file that asks for a command to be run never is) before
// anything is asked of vdm. vdm reads and checks the file again itself; what
// it says at its prompt is what counts.
//
// While a tunnel is up, the page open and its window seen, the list is read
// again every few seconds, so the tunnel's line follows it (waiting for its
// server, connected, how much has gone through). With every tunnel off the
// page is at rest; so it is while shut, the window minimized or the session
// locked.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vergence_dm::vpn::Entry;

use super::*;

/// How often the list is read while the page is open.
const EVERY: std::time::Duration = std::time::Duration::from_secs(4);

/// A settings file chosen, as the page read it.
#[derive(Clone, Debug)]
pub struct Chosen {
    path: String,
    /// Its name and what it is, or why it is not taken.
    read: Result<(String, String), String>,
}

/// What the page knows of the tunnels.
#[derive(Default)]
pub struct Vpns {
    list: Vec<Entry>,
    /// Why there is no list (vdm not running, or one from before it kept VPNs).
    problem: Option<String>,
    /// The tunnel being turned on or off: its row says so instead of its switch.
    busy: Option<(String, bool)>,
    chosen: Option<Chosen>,
    /// The last thing done or gone wrong, in words.
    said: String,
    /// The page is open: the reading thread goes on while this is true.
    open: Option<Arc<AtomicBool>>,
}

#[derive(Clone, Debug)]
pub enum VpnMsg {
    /// Time to read the list; the list, read.
    Read,
    Listed(Result<Vec<Entry>, String>),
    Switch(String, bool),
    Switched(String, bool, Result<(), String>),
    /// "Add a VPN…": the file dialog (main.rs opens it); the file chosen there.
    Import,
    Picked(PathBuf),
    /// The chosen file: add it (the prompt follows), or not.
    Add,
    CancelAdd,
    Remove(String),
    /// The prompt's outcome.
    Elevated(Result<String, String>),
}

impl App {
    /// The page opened: the list, now and every few seconds until it is left.
    pub fn vpn_open(&mut self) {
        if self.vpn.open.is_some() {
            return;
        }
        let open = Arc::new(AtomicBool::new(true));
        self.vpn.open = Some(open.clone());
        let mail = self.mail.clone();
        let _ = std::thread::Builder::new().name("vpn".into()).spawn(move || {
            while open.load(Ordering::Relaxed) && mail.send(Message::Vpn(VpnMsg::Read)) {
                std::thread::sleep(EVERY);
            }
        });
    }

    /// The list now, and again every few seconds for as long as a tunnel is up: after
    /// something was asked that may have changed it, wherever the reading stood.
    fn vpn_read_on(&mut self) {
        if self.vpn.open.is_some() {
            self.vpn_handle(VpnMsg::Read);
        } else if self.page == Page::Vpn {
            self.vpn_open();
        }
    }

    /// The reading ends (the window is not seen, or no tunnel is up); [`App::vpn_open`]
    /// begins it again.
    pub fn vpn_pause(&mut self) {
        if let Some(open) = self.vpn.open.take() {
            open.store(false, Ordering::Relaxed);
        }
    }

    /// Another page: the reading ends, and a file chosen but not added is let go.
    pub fn vpn_close(&mut self) {
        self.vpn_pause();
        self.vpn.chosen = None;
    }

    /// The file dialog for a settings file (from update, which has the window).
    pub fn vpn_choose(&mut self, window: &mut Window) {
        let mail = self.mail.clone();
        let d =
            vergence_widgets::filedialog::FileDialog::open(&self.app_id(), "Add a VPN", self.theme(), move |paths| {
                if let Some(p) = paths.into_iter().next() {
                    mail.send(Message::Vpn(VpnMsg::Picked(p)));
                }
            })
            .accept("Choose")
            .filters(vec![
                vergence_widgets::filedialog::Filter::new("WireGuard settings (.conf)", &["*.conf"]),
                vergence_widgets::filedialog::Filter::new("All files", &[]),
            ]);
        window.open_window(vergence_widgets::window(d));
    }

    fn vpn_elevate(&mut self, words: Vec<String>) {
        self.vpn.said = "Waiting for your answer at the prompt\u{2026}".into();
        let mail = self.mail.clone();
        let _ = std::thread::Builder::new().name("elevate".into()).spawn(move || {
            let w: Vec<&str> = words.iter().map(String::as_str).collect();
            mail.send(Message::Vpn(VpnMsg::Elevated(vergence_dm::elevate::request(&w))));
        });
    }

    pub fn vpn_handle(&mut self, m: VpnMsg) {
        match m {
            VpnMsg::Read => {
                let mail = self.mail.clone();
                let _ = std::thread::Builder::new().name("vpn-list".into()).spawn(move || {
                    mail.send(Message::Vpn(VpnMsg::Listed(vergence_dm::vpn::list())));
                });
            }
            VpnMsg::Listed(Ok(list)) => {
                // With no tunnel up nothing on the page changes by itself: the reading
                // rests until something is asked here (a switch, a VPN added or removed).
                if !reads_again(&list, self.vpn.busy.is_some()) {
                    self.vpn_pause();
                }
                self.vpn.list = list;
                self.vpn.problem = None;
            }
            VpnMsg::Listed(Err(why)) => {
                // vdm is not answering: asked again when the page is next opened, not for ever.
                self.vpn_pause();
                self.vpn.list.clear();
                self.vpn.problem = Some(why);
            }
            VpnMsg::Switch(name, on) => {
                if self.vpn.busy.is_some() {
                    return;
                }
                self.vpn.busy = Some((name.clone(), on));
                self.vpn.said.clear();
                let mail = self.mail.clone();
                let _ = std::thread::Builder::new().name("vpn-switch".into()).spawn(move || {
                    let done = if on { vergence_dm::vpn::up(&name) } else { vergence_dm::vpn::down(&name) };
                    mail.send(Message::Vpn(VpnMsg::Switched(name, on, done)));
                });
            }
            VpnMsg::Switched(name, on, done) => {
                self.vpn.busy = None;
                if let Err(why) = done {
                    self.vpn.said = format!("{name} was not turned {}: {why}.", if on { "on" } else { "off" });
                }
                self.vpn_read_on();
            }
            // The dialog itself is opened by update (vpn_choose).
            VpnMsg::Import => {}
            VpnMsg::Picked(path) => {
                self.vpn.said.clear();
                self.vpn.chosen = Some(chosen(&path, self.vpn.list.iter().map(|e| e.name.as_str())));
            }
            VpnMsg::CancelAdd => self.vpn.chosen = None,
            VpnMsg::Add => {
                if let Some(Chosen { path, read: Ok(_) }) = self.vpn.chosen.take() {
                    self.vpn_elevate(vec!["vpn.add".into(), path]);
                }
            }
            VpnMsg::Remove(name) => self.vpn_elevate(vec!["vpn.remove".into(), name]),
            VpnMsg::Elevated(done) => {
                self.vpn.said = match done {
                    Ok(said) => sentence(&said),
                    Err(why) => format!("Not done: {why}."),
                };
                self.vpn_read_on();
            }
        }
    }

    pub fn vpn_page(&self) -> Element<Message> {
        let v = &self.vpn;
        let about = "Private tunnels to another network (WireGuard): your home or office from away, or a provider's. Anyone using this computer can turn one on; adding or removing one takes an administrator.";
        let small = |text: &str, m: VpnMsg, name: String| -> Element<Message> {
            button(label(text).size(12.0)).padding(Padding::hv(4.0, 12.0)).on_press(Message::Vpn(m)).name(&name)
        };
        let mut items = Vec::new();
        if let Some(why) = &v.problem {
            // A vdm still running from before the update does not know the question.
            let how = if why == "not understood" {
                "Vergence's login service (vdm) keeps them, and the one running is from before it did. Restart the computer to finish the update.".to_string()
            } else {
                format!("Vergence's login service (vdm) keeps them, and did not answer: {why}.")
            };
            items.push(self.group(None, vec![setting("VPNs cannot be shown", &how, space())]));
            return self.page_layout("VPN", about, items);
        }
        let rows: Vec<Element<Message>> = v
            .list
            .iter()
            .map(|e| {
                let control: Element<Message> = match &v.busy {
                    Some((name, on)) if *name == e.name => {
                        label(if *on { "Turning on\u{2026}" } else { "Turning off\u{2026}" }).dim()
                    }
                    _ => {
                        let name = e.name.clone();
                        row(vec![
                            small("Remove", VpnMsg::Remove(e.name.clone()), format!("Remove {}", e.name)),
                            switch(e.up, move |on| Message::Vpn(VpnMsg::Switch(name.clone(), on))).name(&e.name),
                        ])
                        .spacing(12.0)
                        .align(Align::Center)
                    }
                };
                setting(&e.name, &entry_words(e), control)
            })
            .collect();
        if rows.is_empty() {
            items.push(self.group(
                None,
                vec![setting(
                    "No VPN yet",
                    "Add one from the WireGuard settings file (.conf) its server's administrator or your provider gave you.",
                    space(),
                )],
            ));
        } else {
            items.push(self.group(None, rows));
        }
        // The file chosen: what it is, before anything is asked.
        match &v.chosen {
            Some(Chosen { read: Ok((name, summary)), .. }) => {
                let buttons = row(vec![
                    space().width(Length::FILL),
                    button(label("Cancel").size(12.0))
                        .padding(Padding::hv(4.0, 12.0))
                        .on_press(Message::Vpn(VpnMsg::CancelAdd)),
                    button(label("Add\u{2026}").size(12.0))
                        .look(ButtonLook::Accent)
                        .padding(Padding::hv(4.0, 14.0))
                        .on_press(Message::Vpn(VpnMsg::Add))
                        .name(format!("Add {name}")),
                ])
                .spacing(8.0)
                .width(Length::FILL);
                items.push(self.group(
                    Some(&format!("Add {name}")),
                    vec![
                        setting(name, &format!("A tunnel {summary}."), space()),
                        panel(buttons).padding(Padding::hv(8.0, 12.0)).width(Length::FILL),
                    ],
                ));
            }
            Some(Chosen { path, read: Err(why) }) => {
                items.push(self.group(
                    Some("Not added"),
                    vec![setting(&file_name(path), &sentence(why), small("OK", VpnMsg::CancelAdd, "Dismiss".into()))],
                ));
            }
            None => {}
        }
        if !v.said.is_empty() {
            items.push(label(v.said.clone()).size(12.0));
        }
        if v.chosen.is_none() {
            items.push(
                row(vec![space().width(Length::FILL), small("Add a VPN\u{2026}", VpnMsg::Import, "Add a VPN".into())])
                    .width(Length::FILL),
            );
        }
        self.page_layout("VPN", about, items)
    }
}

/// Whether the list is read again in a few seconds: only while a tunnel is up (its line
/// follows its server answering and what has gone through) or is being turned on or off.
/// With every tunnel off the page is at rest: no timer, nothing asked of vdm.
pub fn reads_again(list: &[Entry], busy: bool) -> bool {
    busy || list.iter().any(|e| e.up)
}

/// A chosen file as the page reads it, as the person: at most the size a settings file may
/// be, then vergence-dm's own check. `kept`: the names kept already.
fn chosen<'a>(path: &std::path::Path, mut kept: impl Iterator<Item = &'a str>) -> Chosen {
    use std::io::Read;
    let shown = path.to_string_lossy().into_owned();
    let most = vergence_dm::vpn::FILE_MOST as u64;
    let bytes = std::fs::File::open(path).and_then(|f| {
        let mut b = Vec::new();
        f.take(most + 1).read_to_end(&mut b).map(|_| b)
    });
    let read = match bytes {
        Err(e) => Err(format!("the file could not be read ({e})")),
        Ok(b) => vergence_dm::vpn::read(&shown, &b).and_then(|r| {
            if kept.any(|k| k == r.name) {
                Err(format!("a VPN named {} is kept here already; remove it first, or rename the file", r.name))
            } else {
                Ok((r.name, r.summary))
            }
        }),
    };
    Chosen { path: shown, read }
}

fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// Words from vdm or a check, as a sentence: a capital first, a full stop last.
pub fn sentence(text: &str) -> String {
    let t = text.trim().trim_end_matches('.');
    let mut c = t.chars();
    match c.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), c.as_str()),
        None => String::new(),
    }
}

/// A count of bytes for a person: "0 bytes", "840 bytes", "12.4 kB", "3.1 MB", "2.25 GB".
pub fn bytes_words(n: u64) -> String {
    match n {
        0..=999 => format!("{n} bytes"),
        1_000..=999_999 => format!("{:.1} kB", n as f64 / 1e3),
        1_000_000..=999_999_999 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.2} GB", n as f64 / 1e9),
    }
}

/// "5 seconds", "1 minute", "2 hours".
fn ago_words(secs: u64) -> String {
    let (n, unit) = match secs {
        0..=89 => (secs.max(1), "second"),
        90..=5399 => ((secs + 30) / 60, "minute"),
        _ => ((secs + 1800) / 3600, "hour"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// A tunnel's line: how it is, where it goes, what it carries.
pub fn entry_words(e: &Entry) -> String {
    let carries = if e.everything {
        "all of this computer's network traffic".to_string()
    } else if e.carries.is_empty() {
        "no networks".to_string()
    } else {
        format!("traffic for {}", e.carries)
    };
    let server = if e.server.is_empty() { "no fixed server".to_string() } else { e.server.clone() };
    if !e.up {
        return format!("Off. To {server}, carrying {carries}.");
    }
    match e.handshake_ago {
        Some(ago) if e.connected() => format!(
            "Connected to {server}, carrying {carries}. Last heard from {} ago; {} received, {} sent.",
            ago_words(ago),
            bytes_words(e.received),
            bytes_words(e.sent)
        ),
        Some(ago) => format!(
            "On, but {server} has not answered for {}. Carrying {carries}; nothing gets through until it answers.",
            ago_words(ago)
        ),
        None => format!("On, waiting for {server} to answer. Carrying {carries}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lab() -> Entry {
        Entry {
            name: "Lab-WG".into(),
            server: "vpn.example.net:51820".into(),
            carries: "10.44.0.0/24".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_tunnels_line() {
        assert_eq!(entry_words(&lab()), "Off. To vpn.example.net:51820, carrying traffic for 10.44.0.0/24.");
        let waiting = Entry { up: true, ..lab() };
        assert_eq!(
            entry_words(&waiting),
            "On, waiting for vpn.example.net:51820 to answer. Carrying traffic for 10.44.0.0/24."
        );
        let on = Entry { up: true, handshake_ago: Some(42), received: 1_240_000, sent: 840, ..lab() };
        assert_eq!(
            entry_words(&on),
            "Connected to vpn.example.net:51820, carrying traffic for 10.44.0.0/24. Last heard from 42 seconds ago; 1.2 MB received, 840 bytes sent."
        );
        let gone = Entry { up: true, handshake_ago: Some(600), ..lab() };
        assert!(entry_words(&gone).starts_with("On, but vpn.example.net:51820 has not answered for 10 minutes."));
        let all = Entry { everything: true, carries: String::new(), ..lab() };
        assert_eq!(
            entry_words(&all),
            "Off. To vpn.example.net:51820, carrying all of this computer's network traffic."
        );
        let nowhere = Entry { server: String::new(), ..lab() };
        assert!(entry_words(&nowhere).starts_with("Off. To no fixed server"));
    }

    #[test]
    fn the_page_rests_while_no_tunnel_is_up() {
        let off = lab();
        let on = Entry { up: true, ..lab() };
        assert!(!reads_again(&[], false));
        assert!(!reads_again(&[off.clone()], false));
        assert!(reads_again(&[off.clone(), on], false));
        assert!(reads_again(&[off], true), "one is being turned on: its line is about to change");
    }

    #[test]
    fn amounts_and_times_in_words() {
        assert_eq!(bytes_words(0), "0 bytes");
        assert_eq!(bytes_words(999), "999 bytes");
        assert_eq!(bytes_words(12_400), "12.4 kB");
        assert_eq!(bytes_words(3_100_000), "3.1 MB");
        assert_eq!(bytes_words(2_250_000_000), "2.25 GB");
        assert_eq!(ago_words(0), "1 second");
        assert_eq!(ago_words(1), "1 second");
        assert_eq!(ago_words(89), "89 seconds");
        assert_eq!(ago_words(90), "2 minutes");
        assert_eq!(ago_words(3600), "60 minutes");
        assert_eq!(ago_words(7200), "2 hours");
        assert_eq!(
            sentence("the VPN Lab-WG is kept; turn it on in Settings"),
            "The VPN Lab-WG is kept; turn it on in Settings."
        );
        assert_eq!(sentence("line 6: no."), "Line 6: no.");
        assert_eq!(sentence(""), "");
    }

    #[test]
    fn a_chosen_file_is_read_before_anything_is_asked() {
        let dir = std::env::temp_dir().join(format!("vergence-settings-vpn-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("Lab WG.conf");
        std::fs::write(
            &good,
            "[Interface]\nPrivateKey = YAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=\nAddress = 10.45.0.2/24\n[Peer]\nPublicKey = xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=\nAllowedIPs = 10.44.0.0/24\nEndpoint = vpn.example.net:51820\n",
        )
        .unwrap();
        let c = chosen(&good, std::iter::empty());
        assert_eq!(
            c.read,
            Ok(("Lab-WG".to_string(), "to vpn.example.net:51820, carrying traffic for 10.44.0.0/24".to_string()))
        );
        // The same name kept already; a file that is not one; no file at all.
        assert!(chosen(&good, ["Lab-WG"].into_iter()).read.unwrap_err().contains("kept here already"));
        let bad = dir.join("notes.txt");
        std::fs::write(&bad, "hello\n").unwrap();
        assert!(chosen(&bad, std::iter::empty()).read.is_err());
        assert!(chosen(&dir.join("gone.conf"), std::iter::empty()).read.unwrap_err().contains("could not be read"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
