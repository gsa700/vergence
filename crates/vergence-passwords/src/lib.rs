//! Passwords: the window to the saved passwords.
//!
//! The service (vergence-keys) keeps them. This window has the list, and a
//! secret only when the person has said yes to that one at the server's prompt:
//! each Show and each Copy asks. Its messages are vergence_dm::keys::window's.
//!
//! link.rs is the connection, on a thread; model.rs what the window knows and
//! what becomes of it, with no window in it; view.rs what is drawn; made.rs the
//! passwords made for a person; import.rs another program's file; export.rs the
//! one the service writes all of them to.
//!
//! Rule: a secret is kept only in `Shown` and `Form`, which wipe it as they go.
//! What the toolkit and the display server draw from is out of reach here.

mod backup;
mod export;
mod import;
mod link;
mod made;
mod model;
mod view;

use link::{News, Queue};
use model::{Effect, Model, Page};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use vergence_ui::{AppCommand as C, Role};
use vergence_widgets::ask::{Ask, Said};
use vergence_widgets::filedialog::FileDialog;
use vergence_widgets::{BarRow, Element, Input, Program, Theme, Waker, Window};

const APP_ID: &str = "vergence-passwords";
/// A secret in this window goes by itself.
const TICK: u64 = 1;
/// A service that says nothing is from before an update.
const SILENT: u64 = 2;
/// Closing waits for an export's file to be gone, but no longer than this.
const CLOSING: u64 = 3;

/// No Debug: what is typed is in it.
#[derive(Clone)]
enum Msg {
    Search(String),
    Pick(vergence_dm::keys::window::Id),
    Add,
    Edit,
    Remove,
    Open,
    CopyUser,
    CopyPassword,
    Show,
    Hide,
    /// The one button of a page that has nothing else.
    Go,
    StartOver,
    /// One of the older copies.
    OldCopy(usize),
    GoBack,
    BackUp,
    Restore,
    Import,
    ImportAlso,
    ImportAll,
    ImportNow,
    DeleteFile,
    Export,
    Form(model::Typed),
    Cancel,
    Save,
}

/// A question's answer, on its way back from the question's window.
#[derive(Clone, PartialEq)]
enum Asked {
    /// Where a backup is to go.
    BackUp(PathBuf),
    /// Which one is to be read, and whether to ask first.
    Restore(PathBuf),
    Add(PathBuf),
    /// Another program's file to look at.
    Import(PathBuf),
    DeleteFile(import::Source),
    /// The person knows what it is; and where it is to go.
    Export,
    ExportTo(PathBuf),
    Remove(vergence_dm::keys::window::Id),
    /// Let go of what was typed, and close the window after.
    Discard {
        close: bool,
    },
}

struct Passwords {
    private: bool,
    model: Model,
    socket: PathBuf,
    news: Queue,
    waker: Option<Waker>,
    answers: Rc<std::cell::RefCell<Vec<Asked>>>,
    question: Option<vergence_widgets::ask::Front>,
    find: bool,
    closing: bool,
}

/// `private`: false only for a stand-in's invented entries, so that a picture
/// can be taken of them.
pub fn run(socket: PathBuf, private: bool) -> std::io::Result<()> {
    let window = Passwords {
        private,
        model: Model::new(),
        socket,
        news: Queue::default(),
        waker: None,
        answers: Default::default(),
        question: None,
        find: false,
        closing: false,
    };
    vergence_widgets::run(window, (900, 640))
}

impl Passwords {
    /// After every change: what the model wants sent, copied or timed.
    fn follow(&mut self, window: &mut Window) {
        for e in self.model.effects() {
            match e {
                Effect::Copy(secret) => match std::str::from_utf8(&secret) {
                    Ok(t) => window.copy_secret(t),
                    Err(_) => self.model.note = "This password is not text, and cannot be copied.".into(),
                },
                Effect::Unlock => self.beside(|| {
                    let said = vergence_dm::elevate::request(&["keys.open"]);
                    News::Unlocked(said.err())
                }),
                Effect::Write(number, path, bytes) => self.beside(move || {
                    let done = backup::write(&path, &bytes, number);
                    News::Written(number, path, done)
                }),
                Effect::MakeFile(path) => self.beside(move || {
                    let made = export::make(&path);
                    News::FileMade(path, made)
                }),
                Effect::LookAt(path, file, entries, partly) => self.beside(move || {
                    let source = export::written(&path, &file);
                    News::Exported(path, source, entries, partly)
                }),
                Effect::Discard(path, file) => self.beside(move || {
                    export::discard(&path, &file);
                    News::Discarded
                }),
            }
        }
        // What it asks about went with the list.
        if self.model.page() != Page::List
            && let Some(q) = self.question.take()
        {
            q.close();
        }
        match self.model.shown_until() {
            // On the second, so that the words count down evenly.
            Some(until) => {
                let left = until.saturating_duration_since(Instant::now());
                let part = Duration::from_nanos(u64::from(left.subsec_nanos()));
                window.wake_after(TICK, part + Duration::from_millis(5));
            }
            None => window.cancel_timer(TICK),
        }
        window.redraw();
    }

    /// What takes a while, on a thread of its own.
    fn beside(&self, work: impl FnOnce() -> News + Send + 'static) {
        let (news, waker) = (self.news.clone(), self.waker.clone());
        std::thread::spawn(move || {
            news.push(work());
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    /// The panel to say which file; the answer comes as the questions' do.
    fn choose(&self, title: &str, save: Option<String>, then: fn(PathBuf) -> Asked, window: &mut Window) {
        let (answers, waker) = (self.answers.clone(), self.waker.clone());
        let done = move |paths: Vec<PathBuf>| {
            if let Some(path) = paths.into_iter().next() {
                answers.borrow_mut().push(then(path));
                if let Some(w) = &waker {
                    w.wake();
                }
            }
        };
        let dialog = if let Some(name) = save {
            FileDialog::save(APP_ID, title, &name, self.theme(), done)
        } else {
            FileDialog::open(APP_ID, title, self.theme(), done).accept("Choose")
        };
        window.open_window(vergence_widgets::window(dialog));
    }

    fn ask(&mut self, title: &str, words: [&str; 4], then: Asked, window: &mut Window) {
        let [words, detail, go, stay] = words;
        if let Some(q) = self.question.as_ref().filter(|q| q.open()) {
            return q.bring();
        }
        let (answers, waker) = (self.answers.clone(), self.waker.clone());
        let ask = Ask::new(APP_ID, words, detail, go, stay).private(title, self.private).answer(move |said| {
            if said == Said::Go {
                answers.borrow_mut().push(then.clone());
                if let Some(w) = &waker {
                    w.wake();
                }
            }
        });
        self.question = Some(ask.front());
        window.open_window(vergence_widgets::window(ask));
    }

    fn discard(&mut self, close: bool, window: &mut Window) {
        let words = if self.model.form.as_ref().is_some_and(|f| f.id.is_some()) {
            "Discard your changes?"
        } else {
            "Discard the new entry?"
        };
        let words = [words, "What you typed is not saved.", "Discard", "Keep editing"];
        self.ask("Discard", words, Asked::Discard { close }, window);
    }

    /// Escape, or Cancel: asked about where something was typed.
    fn leave_form(&mut self, window: &mut Window) {
        if self.model.saving() {
            // Its answer is on the way, and would be taken for the next one's.
        } else if self.model.form.as_ref().is_some_and(|f| f.touched) {
            self.discard(false, window);
        } else {
            self.model.form = None;
        }
    }
}

impl Program for Passwords {
    type Message = Msg;

    fn title(&self) -> String {
        "Passwords".into()
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    /// A private window, and a copy that is a secret.
    fn bus_needs(&self) -> u32 {
        81
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Sidebar,
            min: (680.0, 440.0),
            private: self.private,
            ..Default::default()
        }
    }

    fn under_bar(&self) -> bool {
        true
    }

    fn bar_row(&self) -> Option<BarRow> {
        Some(if self.model.on_list() { BarRow::title().from(view::SIDEBAR) } else { BarRow::title() })
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        view::view(&self.model, t)
    }

    fn waker(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        link::start(self.socket.clone(), self.news.clone(), waker);
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        let mut gone = false;
        for n in self.news.take() {
            if matches!(n, News::Up(_)) {
                window.wake_after(SILENT, Duration::from_secs(5));
            }
            gone |= matches!(n, News::Discarded);
            self.model.news(n);
        }
        let answers = std::mem::take(&mut *self.answers.borrow_mut());
        for a in answers {
            match a {
                Asked::Remove(id) => self.model.remove(id),
                Asked::BackUp(path) => self.model.back_up(path),
                Asked::Restore(path) if self.model.page() == Page::List => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let words = format!("Add what is missing from “{name}”?");
                    let detail = "Entries you removed since it was made come back. Nothing you have now is changed.";
                    self.ask("Restore", [&words, detail, "Add…", "Cancel"], Asked::Add(path), window);
                }
                Asked::Restore(path) | Asked::Add(path) => {
                    self.beside(move || News::Read(backup::read(&path).map_err(|e| e.to_string())));
                }
                Asked::Import(path) => self.beside(move || News::ToImport(import::read(&path))),
                Asked::Export if self.model.can_export() => {
                    self.choose("Export Passwords", Some(export::name()), Asked::ExportTo, window);
                }
                Asked::Export => {}
                Asked::ExportTo(path) => self.model.export(path),
                Asked::DeleteFile(source) => {
                    self.beside(move || {
                        let done = source.delete();
                        News::Deleted(source, done)
                    });
                }
                Asked::Discard { close: true } => window.close(),
                Asked::Discard { close: false } if self.model.saving() => {}
                Asked::Discard { close: false } => self.model.form = None,
            }
        }
        self.follow(window);
        if self.closing && gone {
            window.close();
        }
        true
    }

    fn timer(&mut self, id: u64, window: &mut Window) -> bool {
        match id {
            TICK => self.model.tick(Instant::now()),
            SILENT => self.model.silent(),
            CLOSING => window.close(),
            _ => return false,
        }
        self.follow(window);
        true
    }

    /// Minimized, or behind a lock: a secret does not wait there.
    fn seen(&mut self, seen: bool, window: &mut Window) {
        if !seen {
            self.model.hide();
            self.follow(window);
        }
    }

    fn clipboard(&mut self, kinds: &[String]) {
        let there = |k: &str| kinds.iter().any(|x| x == k);
        self.model
            .clipboard(there(vergence_protocol::window::COPY_SECRET), there(vergence_protocol::window::COPY_REFUSED));
        // What is said of a copy may have changed: drawn when woken.
        if let Some(w) = &self.waker {
            w.wake();
        }
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        match m {
            Msg::Search(t) => self.model.search = t,
            Msg::Pick(_) | Msg::Add if self.model.saving() => {}
            // The list is still there while something is typed.
            Msg::Pick(_) if self.model.form.as_ref().is_some_and(|f| f.touched) => self.discard(false, window),
            Msg::Pick(id) => {
                self.model.form = None;
                self.model.pick(id);
            }
            Msg::Add => {
                if self.model.form.as_ref().is_some_and(|f| f.touched) {
                    self.discard(false, window);
                } else {
                    self.model.add();
                }
            }
            Msg::Edit => self.model.edit(),
            Msg::Remove => {
                if let Some(e) = self.model.entry() {
                    let (words, id) = (format!("Remove “{}”?", e.name), e.id);
                    let detail = match (e.has_password, e.has_note) {
                        (true, true) => "Its password and its note go with it.",
                        (true, false) => "Its password goes with it.",
                        (false, true) => "Its note goes with it.",
                        (false, false) => "",
                    };
                    let detail = format!(
                        "{detail} The older copies on this computer have it until three more changes are saved: with \
                         Go Back it can be brought back until then."
                    );
                    self.ask("Remove", [&words, detail.trim(), "Remove", "Cancel"], Asked::Remove(id), window);
                }
            }
            Msg::Open => {
                if let Some(link) = self.model.entry().and_then(|e| model::web_link(&e.place))
                    && let Err(e) = std::process::Command::new("vergence-open").arg(link).spawn()
                {
                    self.model.note = format!("The website could not be opened: {e}");
                }
            }
            Msg::CopyUser => {
                if let Some(e) = self.model.entry() {
                    window.copy(&e.user);
                    self.model.note = "The user name is copied.".into();
                }
            }
            Msg::CopyPassword => self.model.ask_secret(vergence_dm::keys::Purpose::Copy),
            Msg::Show => self.model.ask_secret(vergence_dm::keys::Purpose::Show),
            Msg::Hide => self.model.hide(),
            Msg::Go => self.model.go(),
            Msg::StartOver => self.model.start_over(),
            Msg::Form(typed) => self.model.typed(typed),
            Msg::OldCopy(i) => self.model.choose_copy(i),
            Msg::GoBack => self.model.go_back(),
            Msg::BackUp if self.model.can_back_up() => {
                self.choose("Back Up", Some(backup::name()), Asked::BackUp, window)
            }
            Msg::Restore if self.model.can_restore() => {
                self.choose("Restore from a Backup", None, Asked::Restore, window)
            }
            Msg::Import if self.model.can_import() => self.choose("Import Passwords", None, Asked::Import, window),
            Msg::Export if self.model.can_export() => {
                let words = [
                    "Export all your passwords?",
                    "Whoever can read the file has every one of them. For a copy to keep, use Back Up.",
                    "Choose a File…",
                    "Cancel",
                ];
                self.ask("Export", words, Asked::Export, window);
            }
            Msg::BackUp | Msg::Restore | Msg::Import | Msg::Export => {}
            Msg::ImportAlso => self.model.import_also(),
            Msg::ImportAll => self.model.import_all(),
            Msg::ImportNow => self.model.import_now(),
            Msg::DeleteFile => {
                let exported = self.model.exported.as_ref().and_then(|e| e.source.as_ref());
                if let Some(source) = exported.or(self.model.import.as_ref().map(|i| &i.source)).cloned() {
                    let words = format!("Delete “{}”?", source.name());
                    let detail =
                        "It does not go to the Trash: it is gone for good. Copies in backups of your files stay.";
                    self.ask("Delete", [&words, detail, "Delete", "Cancel"], Asked::DeleteFile(source), window);
                }
            }
            Msg::Cancel if self.model.exporting() => drop(self.model.cancel_export()),
            Msg::Cancel if self.model.exported.is_some() => self.model.leave_exported(),
            Msg::Cancel if self.model.import.is_some() => self.model.leave_import(),
            Msg::Cancel if self.model.back.is_some() => self.model.leave_back(),
            Msg::Cancel => self.leave_form(window),
            Msg::Save => self.model.save(),
        }
        self.follow(window);
    }

    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        let Input::Key { sym: vergence_ui::sym::ESCAPE, pressed: true, .. } = input else { return false };
        // Their pages are seen only with the list.
        let list = self.model.page() == Page::List;
        if list && self.model.exporting() {
            self.model.cancel_export();
        } else if list && self.model.exported.is_some() {
            self.model.leave_exported();
        } else if list && self.model.import.is_some() {
            self.model.leave_import();
        } else if self.model.back.is_some() {
            // One that is asked about has the prompt to say no in.
            if !self.model.asking() {
                self.model.leave_back();
            }
        } else if self.model.form.is_some() {
            self.leave_form(window);
        } else {
            return false;
        }
        self.follow(window);
        true
    }

    fn close_asked(&mut self, window: &mut Window) -> bool {
        if self.model.form.as_ref().is_some_and(|f| f.touched) {
            self.discard(true, window);
            return false;
        }
        if self.model.cancel_export() {
            self.closing = true;
            window.wake_after(CLOSING, Duration::from_secs(1));
            self.follow(window);
            return false;
        }
        true
    }

    fn focus_to(&mut self) -> Option<Option<String>> {
        std::mem::take(&mut self.find).then(|| Some("Search".into()))
    }

    fn commands(&self) -> Option<(bool, Vec<C>)> {
        let list = self.model.on_list();
        Some((
            false,
            vec![
                C::role(1, Role::About),
                C::own(2, "File", "New Password", "Ctrl+N").enabled(list && !self.model.read_only).featured(),
                C::own(9, "File", "Import…", "Ctrl+Shift+I").enabled(self.model.can_import()),
                C::own(7, "File", "Back Up…", "").enabled(self.model.can_back_up()),
                C::own(8, "File", "Restore from a Backup…", "").enabled(self.model.can_restore()),
                C::own(10, "File", "Export…", "Ctrl+Shift+E").enabled(self.model.can_export()),
                C::own(5, "File", "Go Back…", "").enabled(self.model.can_go_back()),
                C::own(6, "File", "New Recovery Key…", "").enabled(self.model.can_make_key()),
                C::own(11, "File", "Start Over…", "").enabled(self.model.can_start_over()),
                C::role(3, Role::Find).enabled(list),
                C::role(4, Role::CloseWindow),
            ],
        ))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        match id {
            1 => vergence_widgets::about::open_vergence_about(),
            2 if self.model.on_list() => self.update(Msg::Add, window),
            3 => {
                self.find = true;
                window.redraw();
            }
            4 if self.close_asked(window) => window.close(),
            9 => self.update(Msg::Import, window),
            10 => self.update(Msg::Export, window),
            7 => self.update(Msg::BackUp, window),
            8 => self.update(Msg::Restore, window),
            11 => self.update(Msg::StartOver, window),
            5 | 6 => {
                if id == 5 {
                    self.model.open_back()
                } else {
                    self.model.new_key()
                }
                self.follow(window);
            }
            _ => {}
        }
    }
}
