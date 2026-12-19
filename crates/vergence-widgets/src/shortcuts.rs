//! An app's Keyboard Shortcuts window: every command of its menu that has
//! keys, under the menu it is in, made from the table the menu is drawn
//! from and the keys are matched by (vergence_protocol::commands). Nothing
//! is written here for an app: a key in its table is a line in this window.
//! F1 opens it, and Keyboard Shortcuts in the app menu's Help.

use crate::{
    Align, ButtonLook, Element, Input, Length, Padding, Program, Theme, Window, button, column, label, panel, row,
    scroll, space,
};
use vergence_protocol::commands::{Command, MENUS, Role, keys_for};

pub struct Shortcuts {
    app_id: String,
    theme: Theme,
    /// Each menu's name and its commands' (label, keys).
    groups: Vec<(String, Vec<(String, String)>)>,
}

/// The commands that have keys, by menu: the menus every app has first, in
/// their order, then the app's own as it names them, the menu's own part
/// (Settings) last. Several keys of one command read "Ctrl+R or F5".
pub fn groups(commands: &[Command], terminal: bool) -> Vec<(String, Vec<(String, String)>)> {
    let mut names: Vec<&str> = MENUS.to_vec();
    for c in commands {
        let m = c.menu_shown();
        if !m.is_empty() && !names.contains(&m) {
            names.push(m);
        }
    }
    names.push("");
    names
        .into_iter()
        .filter_map(|menu| {
            let mut lines: Vec<(String, String)> = commands
                .iter()
                .filter(|c| c.menu_shown() == menu)
                .filter_map(|c| {
                    let keys = c.keys_in(commands, terminal);
                    (!keys.is_empty()).then(|| (c.label_shown(""), keys.replace(", ", " or ")))
                })
                .collect();
            // Quit is the desktop's line of every menu, and its key the desktop's.
            if menu.is_empty()
                && let Some(quit) = Role::Quit.info()
            {
                lines.push(("Quit".into(), keys_for(Role::Quit, quit.keys, terminal)));
            }
            let name = if menu.is_empty() { "This app" } else { menu };
            (!lines.is_empty()).then(|| (name.to_string(), lines))
        })
        .collect()
}

impl Shortcuts {
    pub fn new(app_id: &str, commands: &[Command], terminal: bool, theme: Theme) -> Shortcuts {
        Shortcuts { app_id: app_id.into(), theme, groups: groups(commands, terminal) }
    }
}

#[derive(Debug, Clone)]
pub struct Close;

impl Program for Shortcuts {
    type Message = Close;

    fn title(&self) -> String {
        "Keyboard Shortcuts".into()
    }

    fn app_id(&self) -> String {
        self.app_id.clone()
    }

    fn theme(&self) -> Theme {
        self.theme.clone()
    }

    fn view(&self, _: &Theme) -> Element<Close> {
        let mut lines: Vec<Element<Close>> = Vec::new();
        for (menu, commands) in &self.groups {
            lines.push(label(menu.clone()).size(12.0).weight(700).dim());
            for (what, keys) in commands {
                lines.push(
                    row(vec![
                        label(what.clone()).width(Length::FILL),
                        label(keys.clone()).dim().name(format!("{what}: {keys}")),
                    ])
                    .spacing(16.0)
                    .align(Align::Center)
                    .width(Length::FILL),
                );
            }
            lines.push(space().height(Length::Fixed(6.0)));
        }
        panel(
            column(vec![
                scroll(column(lines).spacing(6.0).width(Length::FILL)).width(Length::FILL).height(Length::FILL),
                row(vec![
                    space().width(Length::FILL),
                    button(label("Close").size(12.0))
                        .look(ButtonLook::Accent)
                        .padding(Padding::hv(4.0, 14.0))
                        .on_press(Close)
                        .name("Close"),
                ])
                .align(Align::Center)
                .width(Length::FILL),
            ])
            .spacing(12.0)
            .width(Length::FILL)
            .height(Length::FILL),
        )
        .padding(20.0)
        .radius(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
        .into()
    }

    fn update(&mut self, _: Close, window: &mut Window) {
        window.close();
    }

    /// Escape closes it, as it lets go of anything under way.
    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        if let Input::Key { sym: vergence_ui::sym::ESCAPE, pressed: true, .. } = input {
            window.close();
        }
        false
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: false,
            min: (420.0, 480.0),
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
    use vergence_protocol::commands::Role;

    #[test]
    fn the_window_is_the_table() {
        let commands = [
            Command::own(1, "View", "Reload", "Ctrl+R, F5"),
            Command::role(2, Role::NewTab),
            Command::own(3, "Go", "Back", "Alt+Left"),
            Command::own(4, "View", "No keys", ""),
            Command::role(5, Role::Settings),
            Command::role(6, Role::CloseWindow),
        ];
        let g = groups(&commands, false);
        let names: Vec<&str> = g.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            ["File", "View", "Go", "This app"],
            "the shared menus first, the app's own, its own part last"
        );
        // No Close tab among them: Close window is Ctrl+W, as the menu shows it.
        assert_eq!(g[0].1, [("New tab".to_string(), "Ctrl+T".to_string()), ("Close window".into(), "Ctrl+W".into())]);
        assert_eq!(g[3].1, [("Settings…".to_string(), "Ctrl+,".to_string()), ("Quit".into(), "Ctrl+Q".into())]);
        assert_eq!(
            g[1].1,
            [("Reload".to_string(), "Ctrl+R or F5".to_string())],
            "each key; none for a command with none"
        );
        // A terminal's shifted keys are the ones listed.
        assert_eq!(groups(&commands, true)[0].1[0].1, "Ctrl+Shift+T");
    }
}
