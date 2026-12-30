// A question before something that can't be taken back (ending a process
// from the right-click menu), or word of something that did not happen: a
// modal dialog over the window, as closing a window with a program running
// asks (confirm.rs). Escape cancels.

use std::cell::Cell;
use std::rc::Rc;

use vergence_ui::{Input, Waker, Window, sym};
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Program, Theme, button, column, label, panel, row, space,
};

/// The dialog. Yes goes back through `answer` and a wake of the terminal's
/// window; Cancel, Escape, or the dialog's own close button, leave things
/// be. With no word for yes it only says something, with one button.
pub struct Ask {
    /// The window's title ("Quit?").
    pub title: String,
    pub heading: String,
    pub yes: Option<&'static str>,
    pub answer: Rc<Cell<bool>>,
    pub waker: Option<Waker>,
    pub theme: Theme,
}

#[derive(Debug, Clone)]
pub enum AskMsg {
    Yes,
    Cancel,
}

impl Program for Ask {
    type Message = AskMsg;
    fn title(&self) -> String {
        self.title.clone()
    }
    fn app_id(&self) -> String {
        "vergence-term".into()
    }
    fn theme(&self) -> Theme {
        self.theme.clone()
    }
    fn view(&self, _: &Theme) -> Element<AskMsg> {
        let mut buttons = vec![space().width(Length::FILL)];
        match self.yes {
            Some(word) => {
                buttons.push(
                    button(label("Cancel").size(12.0))
                        .padding(Padding::hv(4.0, 12.0))
                        .on_press(AskMsg::Cancel)
                        .name("Cancel"),
                );
                buttons.push(
                    button(label(word).size(12.0))
                        .look(ButtonLook::Accent)
                        .padding(Padding::hv(4.0, 14.0))
                        .on_press(AskMsg::Yes)
                        .name(word),
                );
            }
            None => buttons.push(
                button(label("OK").size(12.0))
                    .look(ButtonLook::Accent)
                    .padding(Padding::hv(4.0, 14.0))
                    .on_press(AskMsg::Cancel)
                    .name("OK"),
            ),
        }
        panel(
            column(vec![
                label(self.heading.clone()).size(15.0).weight(600).wrap().width(Length::FILL),
                row(buttons).spacing(8.0).align(Align::Center).width(Length::FILL),
            ])
            .spacing(14.0)
            .width(Length::FILL),
        )
        .padding(20.0)
        .radius(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }
    fn update(&mut self, m: AskMsg, window: &mut Window) {
        if matches!(m, AskMsg::Yes) {
            self.answer.set(true);
            if let Some(w) = &self.waker {
                w.wake();
            }
        }
        window.close();
    }
    fn key_first(&mut self, input: &Input, window: &mut Window) -> Option<bool> {
        match input {
            Input::Key { sym: sym::ESCAPE, pressed: true, .. } => {
                window.close();
                Some(false)
            }
            _ => None,
        }
    }
    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: true,
            min: (400.0, 120.0),
            max: (0.0, 0.0),
            alone: false,
            frosted: false,
            ..Default::default()
        }
    }
    fn scale(&mut self, _: f32) -> bool {
        false
    }
}
