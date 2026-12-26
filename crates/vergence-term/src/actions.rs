//! A thing's actions on the right-click menu: what the click is on
//! (things.rs) heads the menu with its lines, the same ones the thing has
//! everywhere (vergence-actions), and a chosen line is carried out here:
//! what ends a process asks first, another user's process goes through the
//! elevation prompt, the rest opens, copies or goes somewhere.

use std::path::Path;

use vergence_actions::{Act, Change, Outcome, Place, Proc, Thing};
use vergence_ui::{MenuLine, Window};

use crate::session::lock;
use crate::settings::config;
use crate::things::{self, Target};
use crate::{Terminal, ask};

/// The menu ids of a thing's lines: THING + the line's own (below
/// vergence_actions::IDS), above the terminal's commands.
pub(crate) const THING: u32 = 100;
/// The line that names the thing: said, never chosen.
const TITLE: u32 = THING + vergence_actions::IDS;

impl Terminal {
    /// The lines for what is under a right click at (x, y), kept as the
    /// thing a chosen line acts on; none where there is no such thing.
    pub(crate) fn thing_lines(&mut self, x: f32, y: f32) -> Vec<MenuLine> {
        self.target = None;
        let found = (|| {
            let (pane, area) = self.pane_at(x, y).filter(|_| y >= self.bar_h)?;
            let cell = self.cell()?;
            let session = self.session(pane)?;
            let folder = Self::folder_of(session);
            let s = lock(&session.screen);
            let pos = s.cell_at(x, y, area, cell);
            let thing = things::thing_at(&s.grid, pos, folder.as_deref().map(Path::new), &crate::program::hostname())?;
            Some((pane, thing, things::at_empty_prompt(&s.grid)))
        })();
        let Some((pane, thing, at_prompt)) = found else { return Vec::new() };
        let place = Place { at_prompt, tabs: true, ..Place::default() };
        let (lines, proc) = match &thing {
            Thing::Process { pid, started } => match Proc::read(*pid).filter(|p| p.started == *started) {
                Some(p) => (vergence_actions::process_lines(&p, place), Some(p)),
                None => return Vec::new(),
            },
            Thing::Path(p) => (vergence_actions::path_lines(p, place), None),
            Thing::Url(_) => (vergence_actions::url_lines(), None),
        };
        let mut out = vec![MenuLine::item(TITLE, &thing.title(), "").enabled(false)];
        out.extend(vergence_actions::menu_lines(lines, THING));
        out.push(MenuLine::Separator);
        self.target = Some(Target { thing, proc, pane });
        out
    }

    /// A line of the thing's menu was chosen: `id` is the line's own.
    pub(crate) fn do_thing(&mut self, id: u32, window: &mut Window) {
        let (Some(act), Some(t)) = (Act::from_id(id), self.target.clone()) else { return };
        let run = |program: &str, args: &[&std::ffi::OsStr]| {
            if let Err(e) = std::process::Command::new(program).args(args).spawn() {
                // No place in the window for it: the session's card (APP-30).
                let said = vergence_widgets::words::not_started(program, &e);
                vergence_widgets::words::card("vergence-term", "Terminal", &said);
            }
        };
        match (&t.thing, act) {
            (Thing::Process { .. }, Act::Change(c)) => {
                let Some(p) = t.proc else { return };
                if c.ends() {
                    self.ask(c.question(&p.name, Some(p.pid)), Some(c.yes_word()), window);
                    self.change_asked = Some((c, p));
                } else {
                    self.change(c, &p, window);
                }
            }
            (Thing::Process { pid, .. }, Act::Monitor) => {
                run("vergence-hw", &["--pid".as_ref(), pid.to_string().as_ref()])
            }
            (Thing::Process { pid, .. }, Act::ShowProgram) => {
                if let Some(path) = vergence_actions::program_path(*pid) {
                    run("vergence-files", &[path.as_os_str()]);
                }
            }
            (Thing::Process { pid, .. }, Act::CopyPid) => window.copy(&pid.to_string()),
            (Thing::Process { .. }, Act::CopyName) => window.copy(t.proc.as_ref().map_or("", |p| p.name.as_str())),
            (Thing::Process { pid, .. }, Act::CopyCommand) => window.copy(&vergence_actions::command_line(*pid)),
            (Thing::Path(p), Act::Open) if p.is_dir() => run("vergence-files", &[p.as_os_str()]),
            (Thing::Path(p), Act::Open) => run("vergence-open", &[p.as_os_str()]),
            (Thing::Path(p), Act::ShowInFiles) => run("vergence-files", &[p.as_os_str()]),
            (Thing::Path(p), Act::CopyPath) => window.copy(&p.to_string_lossy()),
            (Thing::Path(p), Act::NewTabHere) => self.new_tab_in(Some(p.to_string_lossy().into_owned()), window),
            (Thing::Path(p), Act::CdHere) => {
                // Typed into the shell as keys, so its history keeps it; only
                // while it still waits at an empty prompt.
                if let Some(session) = self.session_mut(t.pane) {
                    let waits = things::at_empty_prompt(&lock(&session.screen).grid);
                    if waits {
                        session.pty.write(format!("cd {}\r", things::shell_word(p)).as_bytes());
                    }
                }
            }
            (Thing::Url(u), Act::OpenUrl) => run("vergence-open", &[u.as_ref()]),
            (Thing::Url(u), Act::CopyAddress) => window.copy(u),
            // A line of another kind of thing, or one only System Monitor shows.
            _ => {}
        }
    }

    /// A question (with its word for yes), or word of something, over the window.
    pub(crate) fn ask(&mut self, heading: String, yes: Option<&'static str>, window: &mut Window) {
        let theme = vergence_widgets::Theme::from_desktop(&config("desktop.toml"), true, "[terminal]");
        self.change_yes.set(false);
        window.open_window(vergence_widgets::window(ask::Ask {
            title: yes.map_or_else(|| "Terminal".to_string(), |word| format!("{word}?")),
            heading,
            yes,
            answer: self.change_yes.clone(),
            waker: self.waker.clone(),
            theme,
        }));
    }

    /// Makes a change to a process: the person's own at once; anyone else's
    /// through the elevation prompt, whose answer comes later from a thread.
    /// Only what did not happen is said: a process that ended is seen to.
    fn change(&mut self, c: Change, p: &Proc, window: &mut Window) {
        match vergence_actions::change(p, c, vergence_actions::my_uid()) {
            Outcome::Done(_) => {}
            Outcome::Failed(why) => self.ask(why, None, window),
            Outcome::Ask(words) => {
                let (out, waker) = (self.change_said.clone(), self.waker.clone());
                let _ = std::thread::Builder::new().name("elevate".into()).spawn(move || {
                    let said = vergence_actions::elevated(&words);
                    if let Ok(mut o) = out.lock() {
                        *o = Some(said);
                    }
                    if let Some(w) = waker {
                        w.wake();
                    }
                });
            }
        }
    }

    /// The window woke: a question answered yes, or the elevation prompt's word.
    pub(crate) fn change_answered(&mut self, window: &mut Window) {
        if self.change_yes.replace(false)
            && let Some((c, p)) = self.change_asked.take()
        {
            self.change(c, &p, window);
        }
        let said = self.change_said.lock().ok().and_then(|mut s| s.take());
        if let Some(said) = said.filter(|s| s.starts_with("Not done")) {
            self.ask(said, None, window);
        }
    }
}
