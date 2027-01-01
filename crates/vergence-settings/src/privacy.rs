// Privacy > Agents (meaning milestone 1, step 4, part 2): whether agents
// may ask to use apps at all (desktop.toml [agents] enabled, off by default),
// how long a timed grant lasts ([agents] timed-minutes), and every grant
// the person gave, read from the server over the bus (`ListGrants`), each
// with Take back, and Take back all (`RevokeGrants`). Taking back asks
// nothing first: the agent only asks again next time.

use super::*;

/// The lengths a timed grant can have, with their names.
const TIMED_CHOICES: [(&str, i64); 7] = [
    ("15 minutes", 15),
    ("30 minutes", 30),
    ("An hour", 60),
    ("2 hours", 120),
    ("4 hours", 240),
    ("8 hours", 480),
    ("A day", 1440),
];

/// desktop.toml's `[agents]`: on, and the timed length in minutes.
pub fn agents_settings(d: &toml::Table) -> (bool, i64) {
    let t = d.get("agents").and_then(|a| a.as_table());
    let on = t.and_then(|t| t.get("enabled")).and_then(|v| v.as_bool()).unwrap_or(false);
    let minutes = t.and_then(|t| t.get("timed-minutes")).and_then(|v| v.as_integer()).unwrap_or(60);
    (on, minutes)
}

/// desktop.toml's `[remote] enabled`: whether Vergence Remote may reach this
/// computer (remote milestone 1; off by default).
pub fn remote_enabled(d: &toml::Table) -> bool {
    d.get("remote").and_then(|a| a.as_table()).and_then(|t| t.get("enabled")).and_then(|v| v.as_bool()).unwrap_or(false)
}

/// The grants, from the server, mailed back.
pub fn fetch(mail: Mail) {
    std::thread::spawn(move || {
        let Ok(mut bus) = vergence_protocol::Client::connect("vergence-settings") else { return };
        if let Ok(ServerMsg::Grants { grants, .. }) = bus.request(|serial| ClientMsg::ListGrants { serial }) {
            mail.send(Message::Privacy(PrivacyMsg::List(grants)));
        }
    });
}

/// Take grants back (an agent's for an app; all when everything is empty), then read again.
fn revoke(mail: Mail, agent: String, program: String, app: String) {
    std::thread::spawn(move || {
        let Ok(mut bus) = vergence_protocol::Client::connect("vergence-settings") else { return };
        let _ = bus.request(|serial| ClientMsg::RevokeGrants {
            serial,
            agent: agent.clone(),
            program: program.clone(),
            app: app.clone(),
        });
        if let Ok(ServerMsg::Grants { grants, .. }) = bus.request(|serial| ClientMsg::ListGrants { serial }) {
            mail.send(Message::Privacy(PrivacyMsg::List(grants)));
        }
    });
}

#[derive(Debug, Clone)]
pub enum PrivacyMsg {
    List(Vec<vergence_protocol::bus::Grant>),
    /// Take back: agent, its program and app (all empty for all).
    Revoke(String, String, String),
    Enabled(bool),
    Timed(i64),
    /// Vergence Remote may reach this computer.
    Remote(bool),
    /// The desktop keeps recent files (off clears them).
    Recent(bool),
    ClearRecent,
}

/// desktop.toml's `[privacy] recent-files`: whether the desktop keeps the
/// files opened and saved, for Recent (on by default).
pub fn recent_enabled(d: &toml::Table) -> bool {
    d.get("privacy")
        .and_then(|a| a.as_table())
        .and_then(|t| t.get("recent-files"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

/// How a grant reads: "For 42 more minutes", "Until you log out".
fn span_words(g: &vergence_protocol::bus::Grant) -> String {
    let base = match g.span.as_str() {
        "timed" if g.minutes_left == 1 => "For 1 more minute".to_string(),
        "timed" => format!("For {} more minutes", g.minutes_left),
        "session" => "Until you log out".into(),
        "always" => "Always".into(),
        "never" => "Never: it is not asked about".into(),
        _ => "Just now, while it stays connected".into(),
    };
    if g.working { format!("{base}. Working now.") } else { format!("{base}.") }
}

impl App {
    pub fn privacy_message(&mut self, m: PrivacyMsg) {
        match m {
            PrivacyMsg::List(g) => self.grants = Some(g),
            PrivacyMsg::Revoke(agent, program, app) => revoke(self.mail.clone(), agent, program, app),
            PrivacyMsg::Enabled(on) => self.save_table("agents", |t| {
                t.insert("enabled".into(), on.into());
            }),
            PrivacyMsg::Timed(m) => self.save_table("agents", |t| {
                t.insert("timed-minutes".into(), m.into());
            }),
            PrivacyMsg::Remote(on) => self.save_table("remote", |t| {
                t.insert("enabled".into(), on.into());
            }),
            PrivacyMsg::Recent(on) => {
                self.save_table("privacy", |t| {
                    t.insert("recent-files".into(), on.into());
                });
                // Off forgets what was kept, not only what comes.
                if !on {
                    vergence_widgets::files::clear_recent();
                }
            }
            PrivacyMsg::ClearRecent => {
                vergence_widgets::files::clear_recent();
                self.recent_cleared = true;
            }
        }
    }

    /// Privacy > Recent Files (editor milestone 3): whether the desktop keeps
    /// the files opened and saved (the file dialog's Recent, Files' Recent,
    /// Edit's Open Recent), and Clear. One list for every app, so one switch.
    pub fn recent_page(&self) -> Element<Message> {
        let on = recent_enabled(&self.desktop);
        let n = vergence_widgets::files::recent_files().len();
        let kept = match (on, n, self.recent_cleared) {
            (false, ..) => "Nothing is kept.".to_string(),
            (true, 0, true) => "Cleared.".to_string(),
            (true, 0, false) => "None kept yet.".to_string(),
            (true, 1, _) => "1 file is kept.".to_string(),
            (true, n, _) => format!("{n} files are kept."),
        };
        self.page_layout(
            "Recent Files",
            "The files you open and save are kept in a short list, newest first, so you can find them again: Recent in the Open and Save dialog and in Files, and Open Recent in Edit. The list stays on this computer, in your own folder. On a shared computer, or wherever what you opened is nobody's business, turn it off: nothing is kept, and what was kept is forgotten.",
            vec![self.group(
                Some("Recent files"),
                vec![
                    setting(
                        "Remember recently used files",
                        if on {
                            "On: the files you open and save are listed in Recent."
                        } else {
                            "Off: no file is remembered; Recent is empty in every app."
                        },
                        switch(on, |on| Message::Privacy(PrivacyMsg::Recent(on))).name("Remember recently used files"),
                    ),
                    setting(
                        "Clear recent files",
                        &kept,
                        button(label("Clear"))
                            .on_press_if(on && n > 0, Message::Privacy(PrivacyMsg::ClearRecent))
                            .name("Clear recent files"),
                    ),
                ],
            )],
        )
    }

    /// Privacy > Remote (remote milestone 1): whether Vergence Remote may
    /// reach this computer. Off, the desktop opens no socket for it at all.
    pub fn remote_page(&self) -> Element<Message> {
        let on = remote_enabled(&self.desktop);
        let mut items = vec![self.group(
            Some("Vergence Remote"),
            vec![setting(
                "Allow Vergence Remote",
                match (on, self.ssh_is_off()) {
                    (true, true) => {
                        "On, but SSH is off, and Vergence Remote goes through it: allow SSH connections too."
                    }
                    (true, false) => "On: you can reach this computer from another with Vergence Remote, over SSH.",
                    (false, _) => "Off: no one can view or use this computer with Vergence Remote.",
                },
                switch(on, |on| Message::Privacy(PrivacyMsg::Remote(on))).name("Allow Vergence Remote"),
            )],
        )];
        items.extend(self.ssh_groups());
        self.page_layout(
            "Remote",
            "Vergence Remote lets you use this computer from another one as if you were sitting at it: its screens, keyboard and mouse, over SSH with your own keys. Only you can connect (the same account, through SSH); while someone is connected a tile on the dock says who, and End there stops it at once. A connection may blank this computer's screens behind the lock while it works.",
            items,
        )
    }

    pub fn agents_page(&self) -> Element<Message> {
        let (on, minutes) = agents_settings(&self.desktop);
        let names: Vec<String> = TIMED_CHOICES.iter().map(|(n, _)| n.to_string()).collect();
        let at = TIMED_CHOICES.iter().position(|(_, m)| *m == minutes);
        let grants_group = match &self.grants {
            None => self.group(Some("What agents may use"), vec![setting("Reading the list...", "", space())]),
            Some(list) if list.is_empty() => self.group(
                Some("What agents may use"),
                vec![setting(
                    "Nothing yet",
                    "An agent asks the first time it wants to use an app; what you answer is kept here.",
                    space(),
                )],
            ),
            Some(list) => {
                let mut rows: Vec<Element<Message>> = list
                    .iter()
                    .map(|g| {
                        let title = format!("\u{201c}{}\u{201d} and {}", g.agent, g.shown);
                        let control = button(label("Take back"))
                            .on_press(Message::Privacy(PrivacyMsg::Revoke(
                                g.agent.clone(),
                                g.program.clone(),
                                g.app.clone(),
                            )))
                            .name(format!("Take back {}'s use of {}", g.agent, g.shown));
                        let detail = format!(
                            "{} Program: {}.",
                            span_words(g),
                            if g.program.is_empty() { "not known" } else { &g.program }
                        );
                        setting(&title, &detail, control)
                    })
                    .collect();
                rows.push(setting(
                    "Every agent",
                    "Each asks again the next time it wants an app.",
                    button(label("Take back all"))
                        .on_press(Message::Privacy(PrivacyMsg::Revoke(String::new(), String::new(), String::new())))
                        .name("Take back every agent's use of every app"),
                ));
                self.group(Some("What agents may use"), rows)
            }
        };
        self.page_layout(
            "Agents",
            "An agent (an assistant working for you) can read your apps' windows and press, type and choose in them, as you would. It asks you first for each app, in a question the desktop draws, and while it works a tile says so and a ring shows where it acts. It never sees or types into a secret field. Everything it does is logged in ~/.local/state/vergence/agents.log.",
            vec![
                self.group(Some("Agents"), vec![
                    setting("Agents may ask", if on { "When one wants an app you are asked; nothing is allowed until you say." } else { "Off: no agent can read or use anything, whatever you allowed before." }, switch(on, |on| Message::Privacy(PrivacyMsg::Enabled(on))).name("Agents may ask")),
                    setting("A timed answer lasts", "How long the timed answer in an agent's question lasts.", choice(names.clone(), at, move |i| Message::Privacy(PrivacyMsg::Timed(TIMED_CHOICES[i].1))).width(Length::Fixed(160.0)).name("A timed answer lasts")),
                ]),
                grants_group,
            ],
        )
    }
}
