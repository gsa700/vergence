//! `vergence-installer`: the installer's window, in a live session.
//!
//! It asks and it shows; it has no rights of its own and holds no password.
//! The last question, which is what allows the disk to be erased, and the
//! passwords are the system's own prompt's, and the work is `vergence-install`'s.
//! What it finds of the disks and what it takes for a name is that program's
//! own judgment (its library), so that nothing is offered here and refused there.
//!
//! Start reading: [`Page`], then `App::view`.

mod ahead;
mod art;
mod asking;
mod computer;

use ahead::Ahead;
use art::{Art, Film, Other};
use asking::{Line, News};
use computer::{Computer, size};
use vergence_dm::elevate::LOGIN_SHELLS;
use vergence_dm::install::{State, which};
use vergence_dm::keyboard::{Choice, offered};
use vergence_install::disk::Found;
use vergence_install::plan::{self, Plan};
use vergence_install::windows::{Beside, First};
use vergence_ui::{Waker, sym};
use vergence_widgets::{
    Align, ButtonLook, Element, Input, Length, Padding, Program, Theme, Window, button, checkbox, choice, column,
    field, label, panel, progress, radio, row, rule, scroll, space,
};

const SIZE: (u32, u32) = (640, 720);
const PAD: f32 = 28.0;

/// The pages, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Page {
    /// BitLocker's key, before anything is changed: where a disk has it.
    Key,
    Disk,
    Person,
    Protection,
    /// How the computer starts, where a Windows stays on another disk.
    Starting,
    /// Everything said once more, before the system's own question.
    Review,
    /// The step the engine is at, of how many, and its words.
    /// Step this of so many, how much of it is done (of a hundred), in words.
    Working(u8, u8, u8, String),
    Done,
    /// The engine's words, which say what became of the disk too.
    Failed(String),
}

#[derive(Clone)]
enum Msg {
    Choose(usize),
    FullName(String),
    User(String),
    Host(String),
    Shell(usize),
    Encrypt,
    Recovery,
    HaveKey,
    WindowsMenu,
    WindowsFirst(bool),
    Next,
    Back,
    Restart,
    Close,
}

struct App {
    computer: Computer,
    page: Page,
    /// In the computer's disks.
    disk: Option<usize>,
    full_name: String,
    user: String,
    /// The person wrote it: no longer made from their name.
    user_own: bool,
    /// In [`LOGIN_SHELLS`].
    shell: usize,
    host: String,
    host_own: bool,
    encrypt: bool,
    recovery: bool,
    /// Windows in our menu: only where it is asked for. BitLocker asks for its
    /// key when Windows is started from there, and may be on where we do not
    /// see it, or be turned on later.
    windows_menu: bool,
    /// The computer goes on starting as it did, unless it is asked for.
    windows_first: bool,
    /// BitLocker's key is at hand, or not needed: the person says so.
    have_key: bool,
    art: Art,
    line: Line,
    /// vdm's prompt is up, or about to be.
    asking: bool,
    /// Why the last thing asked for did not come about.
    said: String,
    /// The install that is shown was begun by another window: what was chosen
    /// is not known here.
    another: bool,
    /// The stick is being read, up to the install's start.
    ahead: Option<Ahead>,
}

const BREAKS: &str = "To keep Windows, do not choose this disk. It holds the part Windows starts from, even if Windows itself is on another disk. Erase it, and that Windows no longer starts.";

/// Where each of the engine's nine steps begins on the bar, and the end: by the
/// time they take (measured on fast disks and a slow one), mostly the copying.
const BEGINS: [f32; 10] = [0.0, 0.03, 0.08, 0.13, 0.17, 0.74, 0.75, 0.76, 0.78, 1.0];

/// How much of the install is done: `part` of step `at`, of a hundred.
fn behind(at: u8, part: u8) -> f32 {
    let n = usize::from(at).clamp(1, BEGINS.len() - 1);
    BEGINS[n - 1] + (BEGINS[n] - BEGINS[n - 1]) * f32::from(part.min(100)) / 100.0
}

/// The accounts and groups of the system running here, which is the one that is
/// installed.
fn accounts() -> &'static [&'static str] {
    static READ: std::sync::OnceLock<[&'static str; 2]> = std::sync::OnceLock::new();
    READ.get_or_init(|| ["/etc/passwd", "/etc/group"].map(|f| &*std::fs::read_to_string(f).unwrap_or_default().leak()))
}

/// An account's name made from a person's: "Ada Lovelace" is "ada".
fn suggested(full: &str) -> String {
    let first = full.split_whitespace().next().unwrap_or_default().to_lowercase();
    first.chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).take(32).collect()
}

impl App {
    fn new(computer: Computer) -> App {
        // One that will do is chosen already only when it is the only one, and
        // it has nothing on it: anything else is the person's to say.
        let fit: Vec<usize> = (0..computer.disks.len()).filter(|i| computer.disks[*i].1.is_ok()).collect();
        let disk = match fit.as_slice() {
            [one] if computer.disks[*one].1.as_ref().is_ok_and(|f| f.holds.is_empty()) => Some(*one),
            _ => None,
        };
        let mut app = App {
            encrypt: computer.laptop,
            recovery: true,
            windows_menu: false,
            windows_first: true,
            have_key: false,
            art: Art::new(),
            computer,
            page: Page::Disk,
            disk,
            full_name: String::new(),
            user: String::new(),
            user_own: false,
            shell: 0,
            host: String::new(),
            host_own: false,
            line: Line::default(),
            asking: false,
            said: String::new(),
            another: false,
            ahead: None,
        };
        app.page = app.first();
        app.art.show(app.film());
        app
    }

    fn first(&self) -> Page {
        if self.locked() { Page::Key } else { Page::Disk }
    }

    /// What the page's drawing shows.
    fn film(&self) -> Option<Film> {
        let fit = self.computer.disks.iter().filter(|(_, d)| d.is_ok()).count();
        let other = match self.beside().there {
            true => Other::Windows,
            false if fit > 1 => Other::Disk,
            false => Other::None,
        };
        // Not known of an install that another window began.
        let holds = self.chosen().is_none_or(|d| !d.holds.is_empty());
        match self.page {
            Page::Key => Some(Film::Key),
            Page::Disk if fit == 0 => None,
            Page::Disk => Some(Film::Take { other, holds }),
            Page::Starting if self.beside().starts.is_empty() => None,
            Page::Starting => Some(Film::Start { windows_first: self.first_windows(), menu: self.in_menu() }),
            Page::Working(at, ..) => Some(Film::Work { at, other, holds }),
            Page::Done => Some(Film::Work { at: 9, other, holds }),
            _ => None,
        }
    }

    /// One that runs, or is done, is what there is to see.
    fn found_at(mut self, now: Option<State>) -> App {
        if let Some(s @ (State::Step(..) | State::Done)) = now {
            self.another = true;
            self.hear(News::At(s));
            self.art.show(self.film());
        }
        self
    }

    /// What was chosen, and what the session has: its time zone, its keyboard
    /// and its networks.
    fn plan(&self) -> Option<Plan> {
        let d = self.chosen()?;
        let keyboard = self.keyboard()?;
        Some(Plan {
            disk: d.name.clone(),
            sequence: d.sequence,
            bytes: d.bytes,
            encrypt: self.encrypt,
            recovery: self.encrypt && self.recovery,
            user: self.user.clone(),
            full_name: self.full_name.trim().into(),
            shell: LOGIN_SHELLS[self.shell],
            computer: self.host.clone(),
            zone: vergence_types::zone::current().unwrap_or("UTC".into()),
            keyboard,
            networks: std::path::Path::new("/etc/wpa_supplicant/wpa_supplicant.conf").exists(),
            windows_menu: self.in_menu(),
            windows_first: self.first_windows(),
        })
    }

    /// The session's, which the passwords are typed with: with another one they
    /// would not open the new system. None: one that cannot be taken along.
    fn keyboard(&self) -> Option<&'static Choice> {
        let keys = &self.computer.keys;
        // None is set: that is xkb's own, English (US).
        offered(if keys.layout.is_empty() { "us" } else { &keys.layout }, &keys.variant)
    }

    fn install(&mut self) {
        let Some(plan) = self.plan().filter(|_| !self.asking) else { return };
        (self.asking, self.said) = (true, String::new());
        match &mut self.computer.told {
            None => self.line.install(plan),
            Some(told) if told.is_empty() => self.asking = false,
            Some(told) => self.line.pretend(told.remove(0)),
        }
    }

    fn hear(&mut self, n: News) {
        match n {
            News::At(State::Step(n, of, part, words)) => {
                // It reads the stick itself now.
                self.ahead = None;
                self.page = Page::Working(n, of, part, words);
            }
            News::At(State::Done) => {
                self.computer.look_again();
                self.page = Page::Done;
            }
            News::At(State::Failed(why)) => self.page = Page::Failed(why),
            News::Declined => self.said = "Nothing was changed.".into(),
            News::Refused(why) => {
                let why = capital(why.trim_end_matches('.'));
                let after = if why.contains("Nothing was changed") { "" } else { " Nothing was changed." };
                self.said = format!("{why}.{after}");
            }
            News::NoRestart(why) => {
                self.said = format!("{}. Restart from the Vergence menu.", capital(why.trim_end_matches('.')));
            }
        }
        self.asking = false;
    }

    fn chosen(&self) -> Option<&Found> {
        self.computer.disks.get(self.disk?)?.1.as_ref().ok()
    }

    /// Why this page cannot be left yet; empty when there is only something
    /// still to fill in.
    fn wrong(&self) -> Option<String> {
        match self.page {
            Page::Key => (!self.have_key).then(String::new),
            Page::Disk if self.computer.secure_boot => Some(String::new()),
            Page::Disk => self.chosen().is_none().then(String::new),
            Page::Person => {
                if self.user.is_empty() || self.host.is_empty() {
                    return Some(String::new());
                }
                plan::full_name(&self.full_name)
                    .and_then(|()| plan::user_name(&self.user))
                    .and_then(|()| plan::free_name(&self.user, accounts()))
                    .and_then(|()| plan::computer_name(&self.host))
                    .err()
            }
            Page::Review if self.keyboard().is_none() => Some(
                "This keyboard layout cannot be taken along, and with another one your passwords would come out \
                 differently. Choose one in Settings, under Keyboard, then open this window again."
                    .into(),
            ),
            _ => None,
        }
    }

    /// The Windows that stays, with the chosen disk erased.
    fn beside(&self) -> Beside {
        self.chosen().map(|d| self.computer.windows.beside(&d.name)).unwrap_or_default()
    }

    /// Asked for, and the computer's list can be told so.
    fn first_windows(&self) -> bool {
        self.windows_first && self.beside().listed()
    }

    /// BitLocker is on a disk here, whichever is chosen.
    fn locked(&self) -> bool {
        self.computer.windows.volumes.iter().any(|(_, locked)| *locked)
    }

    fn in_menu(&self) -> bool {
        self.windows_menu && !self.beside().starts.is_empty()
    }

    /// The pages a person goes through, and may go back in.
    fn asking_pages(&self) -> Vec<Page> {
        let mut pages = vec![Page::Disk, Page::Person, Page::Protection, Page::Review];
        if self.beside().there {
            pages.insert(3, Page::Starting);
        }
        if self.locked() {
            pages.insert(0, Page::Key);
        }
        pages
    }

    fn place(&self) -> Option<usize> {
        self.asking_pages().iter().position(|p| *p == self.page)
    }

    // ---- the pages ----

    fn key_page(&self, theme: &Theme) -> Vec<Element<Msg>> {
        let mut v = vec![
            title("First, get your Windows recovery key"),
            words(
                "Windows is locked with BitLocker on this computer. When the way a computer starts is changed, Windows can ask for a key of 48 digits. Without it your files in Windows cannot be opened, by you or by anyone else.",
            ),
        ];
        v.extend(self.art.view(theme));
        v.push(group(theme, vec![
            step("1.", "On your phone or another computer, open aka.ms/myrecoverykey and sign in with the Microsoft account you use in Windows. Write the key down. (From work or school: aka.ms/aadrecoverykey.)"),
            step("2.", "Start Windows, search for \u{201c}Manage BitLocker\u{201d} and choose \u{201c}Suspend protection\u{201d}. Do this last: it holds only until Windows starts again."),
            rule(),
            checkbox(self.have_key, "I have my recovery key, or I no longer need this Windows").on_press(Msg::HaveKey),
        ]));
        v
    }

    fn disk_page(&self, theme: &Theme) -> Vec<Element<Msg>> {
        let mut v = vec![
            title("Where should Vergence go?"),
            words(
                "Vergence takes one whole disk and erases it. Your other disks are left alone. Nothing happens until the very end, after you are asked once more.",
            ),
        ];
        if self.computer.secure_boot {
            v.push(note(
                "Secure Boot is on, and Vergence does not start with it. Restart, open the computer's own setup (often F2 or Del as it starts) and turn Secure Boot off. Some computers call it OS Type: choose Other OS there, not Windows UEFI mode. Then start from this stick again.",
            ));
        }
        v.extend(self.art.view(theme));
        let fit = self.computer.disks.iter().enumerate().filter_map(|(i, (_, d))| Some((i, d.as_ref().ok()?)));
        let mut rows: Vec<Element<Msg>> = Vec::new();
        for (i, d) in fit {
            let head = format!("{}, {}{}", named(d), size(d.bytes), if d.usb { ", connected by USB" } else { "" });
            let holds = match d.holds.as_slice() {
                [] => "Nothing that Vergence knows was found on it.".to_string(),
                h => format!("On it now: {}.", h.join(", ")),
            };
            if !rows.is_empty() {
                rows.push(rule());
            }
            rows.push(
                column(vec![
                    radio(self.disk == Some(i), head).on_press(Msg::Choose(i)),
                    row(vec![space().width(Length::Fixed(26.0)), small(holds)]).width(Length::FILL),
                    row(vec![
                        space().width(Length::Fixed(26.0)),
                        small(format!("This is {}.", which(&d.name, &d.serial))),
                    ])
                    .width(Length::FILL),
                ])
                .spacing(3.0)
                .width(Length::FILL),
            );
        }
        if self.beside().breaks {
            v.push(note(BREAKS));
        }
        if rows.is_empty() {
            rows.push(words("This computer has no disk that Vergence can be installed on."));
        }
        v.push(group(theme, rows));
        let not: Vec<Element<Msg>> = self
            .computer
            .disks
            .iter()
            .filter_map(|(name, d)| Some(small(format!("{name}: {}.", d.as_ref().err()?.trim_end_matches('.')))))
            .collect();
        if !not.is_empty() {
            v.push(small("Not offered:".into()));
            v.extend(not);
        }
        v
    }

    fn person_page(&self) -> Vec<Element<Msg>> {
        let line = |name: &str, what: Element<Msg>, help: &str| {
            row(vec![
                label(name).width(Length::Fixed(130.0)),
                column(vec![what.width(Length::FILL).name(name), small(help.into())]).spacing(4.0).width(Length::FILL),
            ])
            .spacing(12.0)
            .width(Length::FILL)
        };
        let wrong = self.wrong().filter(|w| !w.is_empty()).map(|w| format!("{}.", capital(&w)));
        vec![
            title("Who will use it?"),
            words("This becomes the first account. It may change the system's settings, with its password."),
            space().height(Length::Fixed(4.0)),
            line(
                "Your name",
                field(self.full_name.clone(), Msg::FullName).autofocus(),
                "As the login screen shows it.",
            ),
            line(
                "Account name",
                field(self.user.clone(), Msg::User),
                "Short, in small letters. Your home folder has this name.",
            ),
            line("Computer name", field(self.host.clone(), Msg::Host), "How this computer is called on your network."),
            line(
                "Shell",
                choice(LOGIN_SHELLS.map(String::from).to_vec(), Some(self.shell), Msg::Shell),
                "What runs in Terminal. Settings can change it later.",
            ),
            words("Your password is asked for at the end, by Vergence's own prompt. This window never sees it."),
            note(&wrong.unwrap_or_default()),
        ]
    }

    fn protection_page(&self, theme: &Theme) -> Vec<Element<Msg>> {
        let mut rows = vec![
            checkbox(self.encrypt, "Encrypt this disk").on_press(Msg::Encrypt),
            indented(
                "Without encryption, anyone who has the computer can read and change everything on the disk, whatever your own password is. With it, the disk's password is needed first. You type the password each time the computer starts. It is best for a laptop, or anything that could be lost or stolen. It does not protect a computer that someone changed and gave back.",
            ),
        ];
        if self.encrypt {
            rows.extend([
                indented(if self.recovery {
                    "Forget the password and lose the recovery key too, and everything on the disk is gone. Nobody can get it back, and neither can we."
                } else {
                    "Forget the password, and everything on the disk is gone. Nobody can get it back, and neither can we."
                }),
                rule(),
                checkbox(self.recovery, "Give me a recovery key too").on_press(Msg::Recovery),
                indented(
                    "A long number that also opens the disk. It is shown once, for you to write down and keep somewhere other than with the computer.",
                ),
            ]);
        }
        let mut v = vec![title("Should the disk be encrypted?"), group(theme, rows)];
        if self.encrypt {
            v.push(small(
                "The disk's password can be the same as your own or another, with 8 characters or more. It can have the plain letters a to z, digits and signs: it is typed before Vergence has started, where letters like é or ü may come out differently and lock you out.".into(),
            ));
        }
        v
    }

    fn starting_page(&self, theme: &Theme) -> Vec<Element<Msg>> {
        let b = self.beside();
        let mut v = vec![
            title("Windows and Vergence side by side"),
            words(if b.listed() {
                "Each stays on its own disk. The Windows disk is not written to, and Windows stays in the computer's own list of what it can start."
            } else {
                "Each stays on its own disk. The Windows disk is not written to. To start it without Vergence, choose that disk in the computer's own list, which a key opens as it is turned on (often F12, F11 or Esc)."
            }),
        ];
        v.extend(self.art.view(theme));
        let mut rows = Vec::new();
        if b.listed() {
            rows.extend([
                radio(self.windows_first, "Start Windows first").on_press(Msg::WindowsFirst(true)),
                indented(
                    "The computer starts as it does now. To start Vergence, choose it in the computer's own list, which a key opens as it is turned on (often F12, F11 or Esc).",
                ),
                radio(!self.windows_first, "Start Vergence first").on_press(Msg::WindowsFirst(false)),
                indented("The computer starts with Vergence's menu, which waits a few seconds."),
            ]);
        }
        if !b.starts.is_empty() {
            if !rows.is_empty() {
                rows.push(rule());
            }
            rows.push(checkbox(self.in_menu(), "Show Windows in Vergence's menu").on_press(Msg::WindowsMenu));
            rows.push(indented(if b.bitlocker {
                "Started from there, Windows will ask for its recovery key. Without this, start it from the computer's own list."
            } else {
                "Started from there, a Windows locked with BitLocker asks for its recovery key. Without this, start it from the computer's own list."
            }));
        }
        if rows.is_empty() {
            rows.push(words("This Windows starts in an older way, which Vergence's menu does not do."));
        }
        v.push(group(theme, rows));
        v.push(small(
            "The computer's clock stays in local time, as Windows keeps it, so both show the right time.".into(),
        ));
        v
    }

    fn review_page(&self, theme: &Theme) -> Vec<Element<Msg>> {
        let Some(d) = self.chosen() else { return vec![title("No disk is chosen")] };
        let line = |name: &str, what: String| {
            row(vec![label(name).dim().width(Length::Fixed(110.0)), label(what).wrap().width(Length::FILL)])
                .spacing(12.0)
                .width(Length::FILL)
        };
        let lost = match d.holds.as_slice() {
            [] => "Nothing that Vergence knows was found on it. Anything on it is lost.".to_string(),
            h => format!("Everything on it is lost: {}.", h.join(", ")),
        };
        let who = if self.full_name.trim().is_empty() {
            self.user.clone()
        } else {
            format!("{} ({})", self.full_name.trim(), self.user)
        };
        let protection = match (self.encrypt, self.recovery) {
            (false, _) => "Not encrypted",
            (true, false) => "Encrypted, with a password",
            (true, true) => "Encrypted, with a password and a recovery key",
        };
        let mut v = vec![title("Ready to install")];
        if self.beside().breaks {
            v.push(note(BREAKS));
        }
        let windows = self.beside().there.then(|| {
            let first = if self.first_windows() { "Starts first" } else { "Stays, on its own disk" };
            line("Windows", format!("{first}{}", if self.in_menu() { ", and is in Vergence's menu" } else { "" }))
        });
        let mut rows = vec![
            line("Disk", format!("{}, {} ({})", named(d), size(d.bytes), which(&d.name, &d.serial))),
            line("", lost),
            rule(),
            line("Account", format!("{who}, with {}", LOGIN_SHELLS[self.shell])),
            line("Computer", self.host.clone()),
            line("Protection", protection.into()),
        ];
        rows.extend(windows);
        rows.extend([
            rule(),
            line("Keyboard", self.keyboard().map_or(self.computer.keys.layout.clone(), |k| k.name.into())),
            line("From this session", "Time zone and Wi-Fi networks".into()),
        ]);
        v.extend([
            group(theme, rows),
            small("Old files are no longer listed, but they are not wiped: until they are written over, someone with special tools may still recover them.".into()),
            words("Next, Vergence itself asks you to confirm and to choose the password. The disk is erased only after that."),
            note(&self.wrong().unwrap_or(self.said.clone())),
        ]);
        v
    }

    fn working_page(&self, theme: &Theme, at: u8, of: u8, part: u8, doing: &str) -> Vec<Element<Msg>> {
        vec![
            title("Installing Vergence"),
            words("This takes a minute or two on a fast disk, longer on a slow one."),
            self.art.view(theme).unwrap_or_else(space),
            progress(behind(at, part), false).width(Length::FILL),
            small(format!("Step {at} of {of}: {doing}")),
            space().height(Length::Fixed(10.0)),
            words(
                "Leave the stick in and the computer on. You can go on using Vergence meanwhile; closing this window does not stop it.",
            ),
        ]
    }

    fn done_page(&self, theme: &Theme) -> Vec<Element<Msg>> {
        let first = if self.another {
            "If its disk is encrypted, it asks for the disk's password first. Then it shows the login screen."
        } else if self.encrypt {
            "It asks for the disk's password first, then shows the login screen."
        } else {
            "It starts with the login screen."
        };
        let mut v = vec![title("Vergence is installed"), self.art.view(theme).unwrap_or_else(space)];
        match self.computer.first {
            Some(First::Windows { ours }) => {
                v.push(words("Restart, and take the stick out when the screen goes dark. The computer starts Windows, as before."));
                v.push(group(theme, vec![
                    words("To start Vergence"),
                    words(if ours {
                        "As the computer is turned on, press the key that opens its own start list (often F12, F11 or Esc), and choose Vergence."
                    } else {
                        "As the computer is turned on, press the key that opens its own start list (often F12, F11 or Esc), and choose the disk Vergence is on. This computer did not take the name Vergence into its list."
                    }),
                    words(first),
                ]));
            }
            own => {
                v.push(words("Restart, and take the stick out when the screen goes dark."));
                v.push(words(first));
                // It was asked for, and the list says otherwise.
                if own.is_some() && !self.another && self.first_windows() {
                    v.push(words("You chose to start Windows first, but this computer did not take that: it starts Vergence. Its BIOS settings may let you change the order."));
                }
                if own.is_some() || self.beside().there {
                    v.push(words("To start Windows, press the key that opens the computer's own start list as it is turned on (often F12, F11 or Esc), and choose Windows or its disk."));
                }
            }
        }
        v.push(small("What you did in this session stays on neither the stick nor the disk. Copy anything you want to keep to another drive first.".into()));
        v.push(note(&self.said));
        v
    }

    fn failed_page(&self, theme: &Theme, why: &str) -> Vec<Element<Msg>> {
        vec![
            title("Installing did not work"),
            group(theme, vec![words(&capital(why))]),
            small("What was done is written in /run/vergence-install/log until the next restart, for an administrator to read.".into()),
        ]
    }

    fn foot(&self) -> Element<Msg> {
        let wide = Padding::hv(6.0, 18.0);
        let accent =
            |words: &str, m: Msg| button(label(words)).look(ButtonLook::Accent).padding(wide).on_press(m).name(words);
        let plain = |words: &str, m: Msg| button(label(words)).padding(wide).on_press(m).name(words);
        let mut v = match (self.place(), &self.page) {
            (Some(at), _) => {
                let ready = self.wrong().is_none() && !self.asking;
                let of = self.asking_pages().len();
                let last = at + 1 == of;
                let words = if last { "Install\u{2026}" } else { "Continue" };
                let next = if ready {
                    accent(words, Msg::Next)
                } else {
                    button(label(words)).look(ButtonLook::Accent).padding(wide).name(words)
                };
                let back = if at == 0 { plain("Not Now", Msg::Close) } else { plain("Back", Msg::Back) };
                vec![label(format!("{} of {of}", at + 1)).size(11.0).dim(), space().width(Length::FILL), back, next]
            }
            (None, Page::Done) => vec![plain("Later", Msg::Close), accent("Restart\u{2026}", Msg::Restart)],
            (None, Page::Failed(_)) => vec![plain("Close", Msg::Close), accent("Try Again", Msg::Back)],
            _ => vec![],
        };
        if self.place().is_none() {
            v.insert(0, space().width(Length::FILL));
        }
        row(v).spacing(10.0).align(Align::Center).width(Length::FILL)
    }

    fn turn(&mut self, by: isize) {
        let Some(at) = self.place() else { return };
        if let Some(p) = at.checked_add_signed(by).and_then(|n| self.asking_pages().get(n).cloned()) {
            self.page = p;
        }
    }
}

fn named(d: &Found) -> String {
    if d.model.is_empty() { d.name.clone() } else { capital(&d.model) }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn title(t: &str) -> Element<Msg> {
    label(t).size(22.0).weight(600).wrap().width(Length::FILL)
}

fn words(t: &str) -> Element<Msg> {
    label(t).wrap().width(Length::FILL)
}

fn small(t: String) -> Element<Msg> {
    label(t).size(12.0).dim().wrap().width(Length::FILL)
}

fn note(t: &str) -> Element<Msg> {
    label(t).weight(600).wrap().width(Length::FILL)
}

fn step(number: &str, t: &str) -> Element<Msg> {
    row(vec![label(number).weight(600).width(Length::Fixed(20.0)), words(t)]).width(Length::FILL)
}

fn indented(t: &str) -> Element<Msg> {
    row(vec![space().width(Length::Fixed(26.0)), small(t.into())]).width(Length::FILL)
}

/// A card, as Settings has them.
fn group(theme: &Theme, rows: Vec<Element<Msg>>) -> Element<Msg> {
    panel(column(rows).spacing(10.0).width(Length::FILL))
        .color(theme.card)
        .radius(10.0)
        .padding(16.0)
        .width(Length::FILL)
}

impl Program for App {
    type Message = Msg;

    fn title(&self) -> String {
        "Install Vergence".into()
    }

    fn app_id(&self) -> String {
        "vergence-installer".into()
    }

    /// Every field here is a name: no spelling is looked up.
    fn theme(&self) -> Theme {
        let own = format!("[{}]", self.app_id());
        Theme { spell: false, ..Theme::from_desktop(&vergence_widgets::desktop_text(), false, &own) }
    }

    fn view(&self, theme: &Theme) -> Element<Msg> {
        let body = match &self.page {
            Page::Key => self.key_page(theme),
            Page::Disk => self.disk_page(theme),
            Page::Person => self.person_page(),
            Page::Protection => self.protection_page(theme),
            Page::Starting => self.starting_page(theme),
            Page::Review => self.review_page(theme),
            Page::Working(at, of, part, doing) => self.working_page(theme, *at, *of, *part, doing),
            Page::Done => self.done_page(theme),
            Page::Failed(why) => self.failed_page(theme, why),
        };
        let body = scroll(column(body).spacing(12.0).width(Length::FILL)).name("Install").width(Length::FILL);
        panel(
            column(vec![body.height(Length::FILL), self.foot()]).spacing(16.0).width(Length::FILL).height(Length::FILL),
        )
        .color(theme.page)
        .padding(PAD)
        .radius(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        // The prompt is over this: it asks for what was chosen then.
        if self.asking && !matches!(m, Msg::Close) {
            return;
        }
        match m {
            Msg::Choose(i) => self.disk = Some(i),
            Msg::FullName(n) => {
                self.full_name = n;
                if !self.user_own {
                    self.user = suggested(&self.full_name);
                }
                self.name_computer();
            }
            Msg::User(n) => {
                self.user_own = !n.is_empty();
                self.user = n;
                self.name_computer();
            }
            Msg::Host(n) => {
                self.host_own = !n.is_empty();
                self.host = n;
            }
            Msg::Shell(i) => self.shell = i,
            Msg::Encrypt => self.encrypt = !self.encrypt,
            Msg::Recovery => self.recovery = !self.recovery,
            Msg::HaveKey => self.have_key = !self.have_key,
            Msg::WindowsMenu => self.windows_menu = !self.windows_menu,
            Msg::WindowsFirst(first) => self.windows_first = first,
            Msg::Next if self.page == Page::Review => self.install(),
            Msg::Next => self.turn(1),
            // What is on the disks is not what it was.
            Msg::Back if self.place().is_none() => {
                if self.computer.told.is_none() {
                    self.computer = Computer::read();
                }
                (self.page, self.disk, self.another) = (Page::Disk, None, false);
                if !self.have_key {
                    self.page = self.first();
                }
            }
            Msg::Restart => {
                self.said.clear();
                self.line.restart();
            }
            Msg::Back => self.turn(-1),
            Msg::Close => window.close(),
        }
        self.art.show(self.film());
        window.redraw();
    }

    fn waker(&mut self, waker: Waker) {
        self.line.heard_by(waker);
        if self.another {
            self.line.watch();
        }
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        let news = self.line.take();
        let any = !news.is_empty();
        news.into_iter().for_each(|n| self.hear(n));
        self.art.show(self.film());
        if any {
            window.redraw();
        }
        any
    }

    /// Return goes on, but never past the review: that button is pressed.
    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        let Input::Key { sym: sym::RETURN | sym::KP_ENTER, pressed: true, .. } = input else { return false };
        if self.page == Page::Review || self.place().is_none() || self.wrong().is_some() {
            return false;
        }
        self.turn(1);
        self.art.show(self.film());
        window.redraw();
        true
    }

    fn animating(&self) -> bool {
        self.art.moving(self.theme().reduced_motion)
    }

    fn changes_at(&self) -> Option<std::time::Instant> {
        self.art.next(self.theme().reduced_motion)
    }

    fn scale(&mut self, scale: f32) -> bool {
        std::mem::replace(&mut self.art.scale, scale) != scale
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { min: (640.0, 480.0), ..Default::default() }
    }
}

impl App {
    fn name_computer(&mut self) {
        if !self.host_own {
            let kind = if self.computer.laptop { "laptop" } else { "desktop" };
            self.host =
                if self.user.is_empty() { String::new() } else { format!("{}-{kind}", self.user.replace('_', "-")) };
        }
    }

    /// A page as it is after a person was through those before it, for pictures.
    fn shown(mut self, page: &str) -> App {
        self.full_name = "Ada Lovelace".into();
        self.user = suggested(&self.full_name);
        self.name_computer();
        if page != "disk" {
            self.disk = self.computer.disks.iter().position(|(_, d)| d.is_ok());
        }
        self.page = match page {
            "person" => Page::Person,
            "protection" => Page::Protection,
            "key" => Page::Key,
            "starting" => Page::Starting,
            "review" => Page::Review,
            "working" => Page::Working(5, 9, 40, "Copying the system (1.9 of 4.7 GB), about 2 minutes left".into()),
            "done" => Page::Done,
            "failed" => Page::Failed("the system could not be copied: the disk is full. What was on the disk is lost, and it does not start. Installing can be tried again from the beginning.".into()),
            _ => Page::Disk,
        };
        self.art.show(self.film());
        self
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("vergence-installer {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let mut app = App::new(Computer::read());
    if let [what, page] = args.as_slice()
        && what == "--page"
        && std::env::var_os("VERGENCE_INSTALLER_FIXTURE").is_some()
    {
        app = app.shown(page);
    } else if app.computer.told.is_none() {
        app = app.found_at(State::now());
        if !app.another {
            app.ahead = Ahead::begin();
        }
    }
    if let Err(e) = vergence_widgets::run(app, SIZE) {
        eprintln!("vergence-installer: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_name_from_a_persons() {
        for (full, user) in [("Ada Lovelace", "ada"), ("  Jean-Luc P", "jeanluc"), ("\u{c9}lodie", "lodie"), ("", "")] {
            assert_eq!(suggested(full), user);
        }
    }

    #[test]
    fn a_disk_is_chosen_for_nobody_unless_it_is_empty_and_the_only_one() {
        let of = |t: &str| App::new(Computer::made_up(t)).disk;
        assert_eq!(of("disk sda 512110190592 inside A\n"), Some(0));
        assert_eq!(of("no sdb it is the stick\ndisk sda 512110190592 inside A\n"), Some(1));
        assert_eq!(of("disk sda 512110190592 inside A | a Windows volume\n"), None);
        assert_eq!(of("disk sda 512110190592 inside A\ndisk sdb 512110190592 inside B\n"), None);
        assert_eq!(of(""), None);
    }

    #[test]
    fn a_layout_that_cannot_be_taken_along_is_said() {
        let of = |keys: &str| {
            let a = App::new(Computer::made_up(&format!("disk sda 512110190592 inside A\n{keys}"))).shown("review");
            (a.plan().map(|p| p.keyboard.name), a.wrong().is_some())
        };
        assert_eq!(of(""), (Some("English (US)"), false));
        assert_eq!(of("keyboard de"), (Some("German"), false));
        assert_eq!(of("keyboard us,ru"), (None, true));
    }

    #[test]
    fn the_bar_only_goes_forward() {
        let all: Vec<f32> = (1..=9).flat_map(|at| [0, 50, 100].map(|part| behind(at, part))).collect();
        assert!(all.is_sorted() && all[0] == 0.0 && all[26] == 1.0, "{all:?}");
        assert!(behind(5, 100) - behind(5, 0) > 0.5, "the copying is most of it");
        assert!(behind(0, 0) == 0.0 && behind(200, 200) == 1.0);
    }

    #[test]
    fn what_is_asked_for_and_heard() {
        let mut a = App::new(Computer::made_up("disk sda 512110190592 inside A\ntold declined\n")).shown("review");
        (a.encrypt, a.recovery) = (false, true);
        let p = a.plan().unwrap();
        assert_eq!((p.disk.as_str(), p.sequence, p.bytes, p.user.as_str()), ("sda", 1, 512_110_190_592, "ada"));
        assert!(!p.recovery, "a key is for an encrypted disk");
        assert_eq!(Plan::parse(&p.lines().join("\n")), Ok(p));
        a.asking = true;
        a.hear(News::Declined);
        assert!(a.page == Page::Review && !a.asking);
        a.hear(News::Refused("the last request was declined; wait 9 s".into()));
        assert!(a.said.starts_with("The last") && a.said.ends_with("9 s. Nothing was changed."));
        a.hear(News::At(State::Step(5, 9, 40, "Copying".into())));
        assert_eq!(a.page, Page::Working(5, 9, 40, "Copying".into()));
        a.hear(News::At(State::Failed("It is full. Lost.".into())));
        assert_eq!(a.page, Page::Failed("It is full. Lost.".into()));
        // Opened again: one that runs is shown, one that failed is over.
        let again = |s| App::new(Computer::made_up("")).found_at(s).page;
        assert_eq!(again(Some(State::Step(2, 9, 0, "x".into()))), Page::Working(2, 9, 0, "x".into()));
        assert_eq!(again(Some(State::Done)), Page::Done);
        assert_eq!(again(Some(State::Failed("x".into()))), Page::Disk);
    }

    #[test]
    fn a_windows_on_the_other_disk() {
        let disks = "disk sda 512110190592 inside A | x\ndisk sdb 512110190592 inside B\n";
        let of = |more: &str, disk| {
            let mut a = App::new(Computer::made_up(&format!("{disks}{more}"))).shown("review");
            a.disk = Some(disk);
            a
        };
        let mut a = of("windows sda", 1);
        assert_eq!(a.asking_pages().len(), 5);
        let p = a.plan().unwrap();
        assert!(!p.windows_menu && p.windows_first, "in the menu only when asked for, and it starts as before");
        (a.windows_menu, a.windows_first) = (true, false);
        let p = a.plan().unwrap();
        assert!(p.windows_menu && !p.windows_first);
        // Its own disk is chosen: there is none any more.
        let mut gone = of("windows sda", 0);
        gone.windows_menu = true;
        assert!(gone.asking_pages().len() == 4 && !gone.beside().breaks && !gone.plan().unwrap().windows_menu);
        // BitLocker: its key comes first.
        assert!(!of("windows sda bitlocker", 1).plan().unwrap().windows_menu);
        let mut locked = App::new(Computer::made_up(&format!("{disks}windows sda bitlocker")));
        assert!(locked.page == Page::Key && locked.wrong().is_some());
        assert_eq!(locked.asking_pages().len(), 5);
        locked.have_key = true;
        assert!(locked.wrong().is_none());
        // The drawing says "Windows disk" only of one that stays.
        let film = |a: App| App { page: Page::Disk, ..a }.film();
        assert_eq!(film(of("windows sda", 1)), Some(Film::Take { other: Other::Windows, holds: false }));
        assert_eq!(film(of("windows sda", 0)), Some(Film::Take { other: Other::Disk, holds: true }));
        assert_eq!(film(App::new(Computer::made_up("no sda it is the stick"))), None);
        // In two halves, and the one it starts from is chosen.
        assert!(of("windows sda start\nwindows sdb files", 0).beside().breaks);
    }

    #[test]
    fn a_page_is_left_only_when_it_is_right() {
        let mut a = App::new(Computer::made_up("disk sda 512110190592 inside A\n"));
        assert!(a.wrong().is_none() && !a.encrypt);
        a.computer.secure_boot = true;
        assert!(a.wrong().is_some());
        a.page = Page::Person;
        assert_eq!(a.wrong(), Some(String::new()));
        (a.user, a.host) = ("root".into(), "engine".into());
        assert!(a.wrong().unwrap().contains("root"));
        a.user = "ada".into();
        assert!(a.wrong().is_none());
        assert!(App::new(Computer::made_up("laptop\n")).encrypt);
    }
}
