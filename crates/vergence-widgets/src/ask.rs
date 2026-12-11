//! A question a window asks before it does something that cannot be taken
//! back: a modal dialog of that window with two answers, the safe one
//! accented and taken by Return or Escape. Every app asks the same way; the
//! first question is work not yet written when the window closes ("Discard
//! 3 changes?").
//!
//! ```text
//! let mail = self.mail.clone();
//! window.open_window(vergence_widgets::window(
//!     ask::discard("marginal", pending, "edit").answer(move |discard| mail.send(Msg::Closing(discard))),
//! ));
//! ```

use crate::element::{Align, ButtonLook, Element, Length, button, column, label, panel, row, space};
use crate::{Program, Theme, Window};

/// A question with two answers. The person's choice is told to `answer`
/// (true: the one that goes ahead) and the dialog closes; closed from its
/// bar, it is the safe answer.
pub struct Ask {
    app_id: String,
    title: String,
    words: String,
    detail: String,
    go: String,
    stay: String,
    answer: Option<Box<dyn Fn(bool)>>,
    told: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum AskMsg {
    Go,
    Stay,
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
            answer: None,
            told: false,
        }
    }

    pub fn answer(mut self, f: impl Fn(bool) + 'static) -> Ask {
        self.answer = Some(Box::new(f));
        self
    }

    fn tell(&mut self, go: bool) {
        if !self.told {
            self.told = true;
            if let Some(f) = &self.answer {
                f(go);
            }
        }
    }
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
        self.tell(false);
    }
}

impl Program for Ask {
    type Message = AskMsg;

    fn title(&self) -> String {
        self.title.clone()
    }

    fn app_id(&self) -> String {
        self.app_id.clone()
    }

    fn view(&self, _: &Theme) -> Element<AskMsg> {
        let words = column(vec![
            label(self.words.clone()).size(15.0).weight(600).wrap().width(Length::FILL),
            label(self.detail.clone()).dim().wrap().width(Length::FILL),
            space().height(Length::Fixed(6.0)),
            row(vec![
                space().width(Length::FILL),
                button(label(self.go.clone())).on_press(AskMsg::Go).name(self.go.clone()),
                button(label(self.stay.clone()))
                    .look(ButtonLook::Accent)
                    .on_press(AskMsg::Stay)
                    .name(self.stay.clone()),
            ])
            .spacing(8.0)
            .align(Align::Center)
            .width(Length::FILL),
        ])
        .spacing(8.0)
        .width(Length::FILL);
        panel(words).padding(20.0).width(Length::FILL)
    }

    fn update(&mut self, m: AskMsg, window: &mut Window) {
        self.tell(matches!(m, AskMsg::Go));
        window.close();
    }

    /// Return and Escape both take the safe answer: going ahead takes a
    /// press on its own button.
    fn input(&mut self, input: &crate::Input, window: &mut Window) -> bool {
        let crate::Input::Key { sym, pressed: true, .. } = input else { return false };
        if matches!(*sym, vergence_ui::sym::RETURN | vergence_ui::sym::ESCAPE) {
            self.tell(false);
            window.close();
            return true;
        }
        false
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: true,
            min: (360.0, 150.0),
            max: (0.0, 0.0),
            alone: false,
            frosted: false,
            glass: 0.0,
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
        drop(discard("x", 2, "edit").answer(move |go| seen.set(Some(go))));
        assert_eq!(got.get(), Some(false));
    }

    #[test]
    fn answered_once_only() {
        let n = Rc::new(Cell::new(0));
        let count = n.clone();
        let mut a = discard("x", 2, "edit").answer(move |_| count.set(count.get() + 1));
        a.tell(true);
        drop(a);
        assert_eq!(n.get(), 1);
    }
}
