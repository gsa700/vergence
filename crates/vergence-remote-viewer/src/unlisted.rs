//! A shortcut to a computer that is not on the list asks first: the file may have
//! come from anyone, and a stranger's desktop can be made to look like one's own.

use vergence_ui::{Style, WinKind};
use vergence_widgets::ask::{Ask, Said};
use vergence_widgets::{Element, Input, Program, Theme, Window};

pub struct Unlisted {
    host: String,
    ask: Ask,
}

impl Unlisted {
    /// Room for the whole address, however long: it is what is asked about.
    pub fn size(&self) -> (u32, u32) {
        (440, 170 + 20 * (self.host.len() as u32 / 36))
    }

    pub fn new(host: &str) -> Unlisted {
        let detail = "It is not on your list of computers. Connect only if you know it: another computer’s desktop can \
                      be made to look like one of yours.";
        let ask = Ask::new(crate::machines::APP_ID, &format!("Connect to {host}?"), detail, "Connect", "Cancel");
        Unlisted { host: host.into(), ask }
    }
}

impl Program for Unlisted {
    type Message = Said;

    fn title(&self) -> String {
        self.ask.title()
    }

    fn app_id(&self) -> String {
        self.ask.app_id()
    }

    /// Not the list, whose size and place are its own.
    fn role(&self) -> String {
        "unlisted".into()
    }

    fn view(&self, t: &Theme) -> Element<Said> {
        self.ask.view(t)
    }

    fn update(&mut self, m: Said, window: &mut Window) {
        if m == Said::Go {
            window.open_window(Box::new(crate::session::Viewer::new(&self.host)));
        }
        self.ask.update(m, window);
    }

    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        self.ask.input(input, window)
    }

    /// A window as any other's: a dialog belongs to a window, and the server
    /// would not know this for what the person just opened.
    fn style(&self) -> Style {
        let size = (f64::from(self.size().0), f64::from(self.size().1));
        Style { kind: WinKind::Normal, modal: false, min: size, max: size, ..self.ask.style() }
    }
}
