//! `vergence-installer`: the installer's window, in a live session.
//!
//! It asks and it shows; it has no rights of its own and holds no password.
//! The last question, which is what allows the disk to be erased, and the
//! passwords are the system's own prompt's, and the work is `vergence-install`'s.
//! What it finds of the disks and what it takes for a name is that program's
//! own judgment (its library), so that nothing is offered here and refused there.
//!
//! Start reading: [`Page`], then `App::view`.

mod computer;

use computer::{Computer, size};
use vergence_install::disk::Found;
use vergence_install::plan;
use vergence_ui::sym;
use vergence_widgets::{
    Align, ButtonLook, Element, Input, Length, Padding, Program, Theme, Window, button, checkbox, column, field, label,
    panel, progress, radio, row, rule, scroll, space,
};

const SIZE: (u32, u32) = (640, 520);
const PAD: f32 = 28.0;

/// The pages, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Disk,
    Person,
    Protection,
    /// Everything said once more, before the system's own question.
    Review,
    /// The step the engine is at, of how many, and its words.
    Working(usize, usize, &'static str),
    Done,
    Failed,
}

/// Those a person goes through, and may go back in.
const ASKING: [Page; 4] = [Page::Disk, Page::Person, Page::Protection, Page::Review];

#[derive(Clone)]
enum Msg {
    Choose(usize),
    FullName(String),
    User(String),
    Host(String),
    Encrypt,
    Recovery,
    Next,
    Back,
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
    host: String,
    host_own: bool,
    encrypt: bool,
    recovery: bool,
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
        App {
            encrypt: computer.laptop,
            recovery: true,
            computer,
            page: Page::Disk,
            disk,
            full_name: String::new(),
            user: String::new(),
            user_own: false,
            host: String::new(),
            host_own: false,
        }
    }

    fn chosen(&self) -> Option<&Found> {
        self.computer.disks.get(self.disk?)?.1.as_ref().ok()
    }

    /// Why this page cannot be left yet; empty when there is only something
    /// still to fill in.
    fn wrong(&self) -> Option<String> {
        match self.page {
            Page::Disk if self.computer.secure_boot => Some(String::new()),
            Page::Disk => self.chosen().is_none().then(String::new),
            Page::Person => {
                if self.user.is_empty() || self.host.is_empty() {
                    return Some(String::new());
                }
                plan::full_name(&self.full_name)
                    .and_then(|()| plan::user_name(&self.user))
                    .and_then(|()| plan::computer_name(&self.host))
                    .err()
            }
            _ => None,
        }
    }

    fn place(&self) -> Option<usize> {
        ASKING.iter().position(|p| *p == self.page)
    }

    // ---- the pages ----

    fn disk_page(&self, theme: &Theme) -> Vec<Element<Msg>> {
        let mut v = vec![
            title("Where should Vergence go?"),
            words(
                "It takes a whole disk, and everything on that disk is lost. Nothing happens to any disk until the very end, after you are asked once more.",
            ),
        ];
        if self.computer.secure_boot {
            v.push(note(
                "Secure Boot is on. Vergence does not start with it, so it has to be turned off first: restart, open the computer's own setup (often F2 or Del as it starts), and turn Secure Boot off there. Then start from this stick again.",
            ));
        }
        let fit = self.computer.disks.iter().enumerate().filter_map(|(i, (_, d))| Some((i, d.as_ref().ok()?)));
        let mut rows: Vec<Element<Msg>> = Vec::new();
        for (i, d) in fit {
            let head = format!("{}, {}{}", named(d), size(d.bytes), if d.usb { ", connected by USB" } else { "" });
            let holds = match d.holds.as_slice() {
                [] => "It seems to be empty.".to_string(),
                h => format!("On it now: {}.", h.join(", ")),
            };
            if !rows.is_empty() {
                rows.push(rule());
            }
            rows.push(
                column(vec![
                    radio(self.disk == Some(i), head).on_press(Msg::Choose(i)),
                    row(vec![space().width(Length::Fixed(26.0)), small(holds)]).width(Length::FILL),
                ])
                .spacing(3.0)
                .width(Length::FILL),
            );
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
            words("Your password is asked for at the end, by Vergence's own prompt. This window never sees it."),
            note(&wrong.unwrap_or_default()),
        ]
    }

    fn protection_page(&self, theme: &Theme) -> Vec<Element<Msg>> {
        let mut rows = vec![
            checkbox(self.encrypt, "Encrypt this disk").on_press(Msg::Encrypt),
            indented(
                "Without its password nobody can read the disk, not even in another computer. You type the password each time the computer starts. It is best for a laptop, or anything that could be lost or stolen.",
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
                "The disk's password can be the same as your own or another. It can have the plain letters a to z, digits and signs: it is typed before Vergence has started, where letters like é or ü may come out differently and lock you out.".into(),
            ));
        }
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
            [] => "It seems to be empty. Anything on it is lost.".to_string(),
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
        vec![
            title("Ready to install"),
            group(theme, vec![
                line("Disk", format!("{}, {}", named(d), size(d.bytes))),
                line("", lost),
                rule(),
                line("Account", who),
                line("Computer", self.host.clone()),
                line("Protection", protection.into()),
                rule(),
                line("From this session", "Time zone, keyboard layout and Wi-Fi networks".into()),
            ]),
            small("Old files are no longer listed, but they are not wiped: until they are written over, someone with special tools may still recover them.".into()),
            words("Next, Vergence itself asks you to confirm and to choose the password. The disk is erased only after that."),
        ]
    }

    fn working_page(&self, at: usize, of: usize, doing: &str) -> Vec<Element<Msg>> {
        vec![
            title("Installing Vergence"),
            words("This takes a minute or two on a fast disk, longer on a slow one."),
            space().height(Length::Fixed(10.0)),
            progress((at.saturating_sub(1)) as f32 / of.max(1) as f32, false).width(Length::FILL),
            small(format!("Step {at} of {of}: {doing}")),
            space().height(Length::Fixed(10.0)),
            words("Leave the stick in and the computer on. You can go on using Vergence meanwhile."),
        ]
    }

    fn done_page(&self) -> Vec<Element<Msg>> {
        let first = if self.encrypt {
            "It asks for the disk's password first, then shows the login screen."
        } else {
            "It starts with the login screen."
        };
        vec![
            title("Vergence is installed"),
            words("Restart, and take the stick out when the screen goes dark."),
            words(first),
            small("What you did in this session stays on neither the stick nor the disk. Copy anything you want to keep to another drive first.".into()),
        ]
    }

    fn failed_page(&self, theme: &Theme) -> Vec<Element<Msg>> {
        vec![
            title("Installing did not work"),
            group(theme, vec![words("The system could not be copied: the stick could not be read.")]),
            words(
                "What was on the disk is lost, and it does not start. Installing can be tried again from the beginning.",
            ),
            small("What was done is written in /run/vergence-install/log, until the next restart.".into()),
        ]
    }

    fn foot(&self) -> Element<Msg> {
        let wide = Padding::hv(6.0, 18.0);
        let accent =
            |words: &str, m: Msg| button(label(words)).look(ButtonLook::Accent).padding(wide).on_press(m).name(words);
        let plain = |words: &str, m: Msg| button(label(words)).padding(wide).on_press(m).name(words);
        let mut v = match (self.place(), self.page) {
            (Some(at), _) => {
                let ready = self.wrong().is_none();
                let last = at + 1 == ASKING.len();
                let words = if last { "Install\u{2026}" } else { "Continue" };
                let next = if ready {
                    accent(words, Msg::Next)
                } else {
                    button(label(words)).look(ButtonLook::Accent).padding(wide).name(words)
                };
                let back = if at == 0 { plain("Not Now", Msg::Close) } else { plain("Back", Msg::Back) };
                vec![
                    label(format!("{} of {}", at + 1, ASKING.len())).size(11.0).dim(),
                    space().width(Length::FILL),
                    back,
                    next,
                ]
            }
            (None, Page::Done) => vec![plain("Later", Msg::Close), accent("Restart", Msg::Close)],
            (None, Page::Failed) => vec![plain("Close", Msg::Close), accent("Try Again", Msg::Back)],
            _ => vec![],
        };
        if self.place().is_none() {
            v.insert(0, space().width(Length::FILL));
        }
        row(v).spacing(10.0).align(Align::Center).width(Length::FILL)
    }

    fn turn(&mut self, by: isize) {
        let Some(at) = self.place() else { return };
        if let Some(p) = at.checked_add_signed(by).and_then(|n| ASKING.get(n)) {
            self.page = *p;
        }
    }
}

fn named(d: &Found) -> String {
    if d.model.is_empty() { d.name.clone() } else { d.model.clone() }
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
        let body = match self.page {
            Page::Disk => self.disk_page(theme),
            Page::Person => self.person_page(),
            Page::Protection => self.protection_page(theme),
            Page::Review => self.review_page(theme),
            Page::Working(at, of, doing) => self.working_page(at, of, doing),
            Page::Done => self.done_page(),
            Page::Failed => self.failed_page(theme),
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
            Msg::Encrypt => self.encrypt = !self.encrypt,
            Msg::Recovery => self.recovery = !self.recovery,
            Msg::Next => self.turn(1),
            Msg::Back if self.place().is_none() => self.page = Page::Disk,
            Msg::Back => self.turn(-1),
            Msg::Close => window.close(),
        }
        window.redraw();
    }

    /// Return goes on, but never past the review: that button is pressed.
    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        let Input::Key { sym: sym::RETURN | sym::KP_ENTER, pressed: true, .. } = input else { return false };
        if self.page == Page::Review || self.place().is_none() || self.wrong().is_some() {
            return false;
        }
        self.turn(1);
        window.redraw();
        true
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { min: (560.0, 480.0), ..Default::default() }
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
            "review" => Page::Review,
            "working" => Page::Working(5, 9, "copying the system"),
            "done" => Page::Done,
            "failed" => Page::Failed,
            _ => Page::Disk,
        };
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
