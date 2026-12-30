//! A question a window asks before it does something that cannot be taken
//! back: a modal dialog of that window with two answers, the safe one
//! accented and taken by Return or Escape. Every app asks the same way; the
//! first question is work not yet written when the window closes ("Discard
//! 3 changes?"). Work that has a file to go to is asked about with a third
//! answer, Save, accented and taken by Return; Escape is still the safe
//! answer, Cancel.
//!
//! ```text
//! let mail = self.mail.clone();
//! window.open_window(vergence_widgets::window(
//!     ask::discard("marginal", pending, "edit").answer(move |said| mail.send(Msg::Closing(said))),
//! ));
//! ```

use crate::element::{Align, ButtonLook, Element, Length, button, column, label, panel, row, space};
use crate::{Program, Theme, Window};

/// A question with two answers, or three. The person's choice is told to
/// `answer` and the dialog closes; closed from its bar, it is the safe answer.
pub struct Ask {
    app_id: String,
    title: String,
    words: String,
    detail: String,
    go: String,
    stay: String,
    save: Option<String>,
    /// More ways to go ahead, in place of `go` ([`Ask::choices`]).
    others: Vec<String>,
    /// A window of its own, holding nothing ([`Ask::apart`]).
    apart: bool,
    /// It names what its window keeps from screenshots ([`Ask::private`]).
    private: bool,
    front: Front,
    answer: Option<Box<dyn Fn(Said)>>,
    told: bool,
}

/// A question's window, kept by the program that asked: whether it is still
/// open, and a way to bring it forward when the same thing is asked again.
#[derive(Clone, Default)]
pub struct Front(std::rc::Rc<std::cell::RefCell<FrontState>>);

#[derive(Default)]
struct FrontState {
    done: bool,
    wanted: bool,
    /// What it asks about is gone ([`Front::close`]).
    over: bool,
    waker: Option<crate::Waker>,
}

impl Front {
    pub fn open(&self) -> bool {
        !self.0.borrow().done
    }

    /// Asks the window to come forward.
    pub fn bring(&self) {
        self.want(|f| f.wanted = true);
    }

    /// Closes the window, with the safe answer: what it asks about is gone.
    pub fn close(&self) {
        self.want(|f| f.over = true);
    }

    fn want(&self, what: impl FnOnce(&mut FrontState)) {
        let mut f = self.0.borrow_mut();
        what(&mut f);
        if let Some(w) = &f.waker {
            w.wake();
        }
    }
}

/// What the person said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// Go ahead: discard, don't save.
    Go,
    /// The safe answer: keep editing, cancel.
    Stay,
    /// Write the work first (a question made with `save_changes`).
    Save,
    /// One of several ways to go ahead, by its place ([`Ask::choices`]).
    Other(usize),
}

impl Ask {
    /// `go` names the answer that goes ahead ("Discard"), `stay` the safe one
    /// ("Keep editing").
    pub fn new(app_id: &str, words: &str, detail: &str, go: &str, stay: &str) -> Ask {
        Ask {
            app_id: app_id.into(),
            title: words.trim_end_matches('?').into(),
            words: words.into(),
            detail: detail.into(),
            go: go.into(),
            stay: stay.into(),
            save: None,
            others: Vec::new(),
            apart: false,
            private: false,
            front: Front::default(),
            answer: None,
            told: false,
        }
    }

    /// A question with several ways to go ahead (Skip, Keep Both, Replace),
    /// each a button of its own beside the safe answer.
    pub fn choices(app_id: &str, words: &str, detail: &str, others: &[&str], stay: &str) -> Ask {
        let mut a = Ask::new(app_id, words, detail, "", stay);
        a.title = words.trim_end_matches(['?', '.']).into();
        a.others = others.iter().map(|s| s.to_string()).collect();
        a
    }

    /// Something to be told, not asked: one button, OK.
    pub fn notice(app_id: &str, title: &str, words: &str) -> Ask {
        let mut a = Ask::new(app_id, words, "", "", "OK");
        a.title = title.into();
        a
    }

    /// In front in a window of its own, with nothing dimmed or held, for a
    /// program whose window is no place to ask in (the desktop, under every
    /// other window).
    pub fn apart(mut self) -> Ask {
        self.apart = true;
        self
    }

    /// Private, as the window that asks is ([`vergence_ui::Style::private`]):
    /// a dialog is not so by itself. Its title is `title`, not the question:
    /// titles are in lists of windows and in the server's log.
    pub fn private(mut self, title: &str, on: bool) -> Ask {
        self.title = title.into();
        self.private = on;
        self
    }

    /// Its window, to bring forward later.
    pub fn front(&self) -> Front {
        self.front.clone()
    }

    pub fn answer(mut self, f: impl Fn(Said) + 'static) -> Ask {
        self.answer = Some(Box::new(f));
        self
    }

    fn tell(&mut self, said: Said) {
        if !self.told {
            self.told = true;
            if let Some(f) = &self.answer {
                f(said);
            }
        }
    }
}

/// Work that has a file to go to, asked about as it closes: Save, Don't
/// save, Cancel. `name` is the document's.
pub fn save_changes(app_id: &str, name: &str) -> Ask {
    let mut a = Ask::new(
        app_id,
        &format!("Save the changes to “{name}”?"),
        "If you don't save them, they are lost.",
        "Don't save",
        "Cancel",
    );
    a.title = "Save changes".into();
    a.save = Some("Save".into());
    a
}

/// Work not yet written, asked about as the window closes: `n` of `what`
/// ("edit", "change"), with its plural made by an "s".
pub fn discard(app_id: &str, n: usize, what: &str) -> Ask {
    let words = if n == 1 { format!("Discard 1 {what}?") } else { format!("Discard {n} {what}s?") };
    let detail = if n == 1 {
        "It has not been written yet. Discarded, it is gone."
    } else {
        "They have not been written yet. Discarded, they are gone."
    };
    Ask::new(app_id, &words, detail, "Discard", "Keep editing")
}

impl Drop for Ask {
    // Closed from its bar, or its window gone: the safe answer.
    fn drop(&mut self) {
        self.tell(Said::Stay);
        self.front.0.borrow_mut().done = true;
    }
}

impl Program for Ask {
    type Message = Said;

    fn title(&self) -> String {
        self.title.clone()
    }

    fn app_id(&self) -> String {
        self.app_id.clone()
    }

    fn waker(&mut self, waker: crate::Waker) {
        self.front.0.borrow_mut().waker = Some(waker);
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        let (wanted, over) = {
            let mut f = self.front.0.borrow_mut();
            (std::mem::take(&mut f.wanted), f.over)
        };
        if over {
            self.tell(Said::Stay);
            window.close();
        } else if wanted {
            window.activate();
        }
        false
    }

    fn view(&self, _: &Theme) -> Element<Said> {
        let stay =
            || button(label(self.stay.clone())).look(ButtonLook::Accent).on_press(Said::Stay).name(self.stay.clone());
        let mut words = vec![label(self.words.clone()).size(15.0).weight(600).wrap().width(Length::FILL)];
        if !self.detail.is_empty() {
            words.push(label(self.detail.clone()).dim().wrap().width(Length::FILL));
        }
        words.extend(vec![
            space().height(Length::Fixed(6.0)),
            row(match &self.save {
                // Going ahead stands apart, at the start, from Cancel and Save.
                Some(save) => vec![
                    button(label(self.go.clone())).on_press(Said::Go).name(self.go.clone()),
                    space().width(Length::FILL),
                    button(label(self.stay.clone())).on_press(Said::Stay).name(self.stay.clone()),
                    button(label(save.clone())).look(ButtonLook::Accent).on_press(Said::Save).name(save.clone()),
                ],
                None if !self.others.is_empty() => {
                    let mut all = vec![space().width(Length::FILL)];
                    all.extend(
                        (self.others.iter().enumerate())
                            .map(|(i, o)| button(label(o.clone())).on_press(Said::Other(i)).name(o.clone())),
                    );
                    all.push(stay());
                    all
                }
                None if self.go.is_empty() => vec![space().width(Length::FILL), stay()],
                None => vec![
                    space().width(Length::FILL),
                    button(label(self.go.clone())).on_press(Said::Go).name(self.go.clone()),
                    stay(),
                ],
            })
            .spacing(8.0)
            .align(Align::Center)
            .width(Length::FILL),
        ]);
        let words = column(words).spacing(8.0).width(Length::FILL);
        panel(words).padding(20.0).width(Length::FILL)
    }

    fn update(&mut self, m: Said, window: &mut Window) {
        self.tell(m);
        window.close();
    }

    /// Return (the keypad's Enter too) takes the accented answer (Save, or the safe one), Escape the
    /// safe one: going ahead takes a press on its own button.
    fn input(&mut self, input: &crate::Input, window: &mut Window) -> bool {
        let crate::Input::Key { sym, pressed: true, .. } = input else { return false };
        let said = match *sym {
            vergence_ui::sym::RETURN | vergence_ui::sym::KP_ENTER if self.save.is_some() => Said::Save,
            vergence_ui::sym::RETURN | vergence_ui::sym::KP_ENTER | vergence_ui::sym::ESCAPE => Said::Stay,
            _ => return false,
        };
        self.tell(said);
        window.close();
        true
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: !self.apart,
            min: (if self.save.is_some() || !self.others.is_empty() { 420.0 } else { 360.0 }, 150.0),
            max: (0.0, 0.0),
            alone: self.apart,
            frosted: false,
            private: self.private,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn words_count_what_is_lost() {
        assert_eq!(discard("x", 1, "edit").words, "Discard 1 edit?");
        assert_eq!(discard("x", 3, "change").words, "Discard 3 changes?");
        assert_eq!(discard("x", 3, "change").title, "Discard 3 changes");
    }

    #[test]
    fn closed_without_an_answer_it_keeps_the_work() {
        let got = Rc::new(Cell::new(None));
        let seen = got.clone();
        drop(discard("x", 2, "edit").answer(move |said| seen.set(Some(said))));
        assert_eq!(got.get(), Some(Said::Stay));
    }

    #[test]
    fn saving_asks_three_ways() {
        let a = save_changes("x", "notes.txt");
        assert_eq!(a.words, "Save the changes to “notes.txt”?");
        assert_eq!(a.title, "Save changes");
        assert_eq!((a.go.as_str(), a.stay.as_str(), a.save.as_deref()), ("Don't save", "Cancel", Some("Save")));
    }

    #[test]
    fn apart_it_holds_no_window_and_says_when_it_is_gone() {
        let a = Ask::new("x", "Empty?", "", "Empty", "Cancel").apart();
        assert!(a.style().alone && !a.style().modal);
        assert!(discard("x", 1, "edit").style().modal);
        let front = a.front();
        assert!(front.open());
        drop(a);
        assert!(!front.open());
    }

    #[test]
    fn several_ways_ahead_are_told_by_their_place() {
        let got = Rc::new(Cell::new(None));
        let seen = got.clone();
        let mut a = Ask::choices("x", "It is here.", "", &["Skip", "Keep Both"], "Cancel")
            .answer(move |said| seen.set(Some(said)));
        a.tell(Said::Other(1));
        assert_eq!(got.get(), Some(Said::Other(1)));
    }

    #[test]
    fn answered_once_only() {
        let n = Rc::new(Cell::new(0));
        let count = n.clone();
        let mut a = discard("x", 2, "edit").answer(move |_| count.set(count.get() + 1));
        a.tell(Said::Go);
        drop(a);
        assert_eq!(n.get(), 1);
    }
}
