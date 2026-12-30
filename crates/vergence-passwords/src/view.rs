//! What is drawn.

use crate::Msg;
use crate::made::{LONGEST, SHORTEST};
use crate::model::{Form, Model, Page, Typed, web_link, when as when_exactly};
use std::time::{Duration, Instant, SystemTime};
use vergence_dm::keys::State;
use vergence_dm::keys::window::{Entry, kind};
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Theme, button, checkbox, choice, column, field, label, panel, row,
    rule, scroll, slider, space, text_area, vrule,
};

pub const SIDEBAR: f32 = 250.0;

type E = Element<Msg>;

/// Off without a message.
fn press(words: &str, m: Option<Msg>) -> E {
    let b = button(label(words)).name(words);
    match m {
        Some(m) => b.on_press(m),
        None => b,
    }
}

fn line(name: &str, value: E, does: Vec<E>) -> E {
    let mut all = vec![label(name).width(Length::Fixed(110.0)), value.width(Length::FILL)];
    if !does.is_empty() {
        all.push(row(does).spacing(8.0));
    }
    let all = row(all).spacing(10.0).align(Align::Center).width(Length::FILL);
    panel(all).padding(Padding::hv(5.0, 0.0)).width(Length::FILL)
}

fn card(t: &Theme, lines: Vec<E>) -> E {
    let mut all = Vec::new();
    for (i, l) in lines.into_iter().enumerate() {
        if i > 0 {
            all.push(rule());
        }
        all.push(l);
    }
    panel(column(all).width(Length::FILL)).color(t.card).padding(Padding::hv(3.0, 14.0)).width(Length::FILL)
}

fn head(words: &str) -> E {
    label(words).size(12.0).weight(600).dim()
}

fn small(words: &str) -> E {
    label(words).size(12.0).dim().wrap().width(Length::FILL)
}

fn title(words: &str) -> E {
    label(words).size(18.0).weight(700)
}

pub fn view(m: &Model, t: &Theme) -> E {
    if let Some(b) = &m.back {
        return back(m, b.chosen, t);
    }
    if m.page() != Page::List {
        return alone(m);
    }
    let all = match (&m.form, m.entry()) {
        (Some(f), _) => form(f, t),
        (None, Some(e)) => entry(m, e, t),
        (None, None) if !m.listed => vec![],
        (None, None) => vec![title("No passwords yet"), label("Add keeps the first one here.").dim(), small(&m.note)],
    };
    let page = scroll(
        panel(column(all).spacing(14.0).width(Length::FILL))
            .padding(Padding { top: 18.0 + t.top, bottom: 22.0, left: 22.0, right: 22.0 })
            .width(Length::FILL),
    );
    row(vec![side(m, t), vrule().color(t.line), page.width(Length::FILL).height(Length::FILL)])
        .width(Length::FILL)
        .height(Length::FILL)
}

fn side(m: &Model, t: &Theme) -> E {
    let mut side: Vec<E> = vec![
        row(vec![
            field(m.search.clone(), Msg::Search).search().placeholder("Search").name("Search"),
            press("Add", (!m.read_only).then_some(Msg::Add)),
        ])
        .spacing(8.0)
        .align(Align::Center)
        .width(Length::FILL),
    ];
    let mut any = false;
    for (heading, entries) in m.sorted() {
        any = true;
        side.push(panel(label(heading).size(11.0).dim().weight(600)).padding(Padding::hv(8.0, 10.0)));
        for e in entries {
            let mut words = vec![label(name(e)).elide().width(Length::FILL)];
            if !e.user.is_empty() {
                words.push(label(e.user.clone()).size(11.0).dim().elide().width(Length::FILL));
            }
            let here = m.chosen == Some(e.id) && m.form.as_ref().is_none_or(|f| f.id.is_some());
            side.push(
                button(column(words).spacing(1.0).width(Length::FILL))
                    .look(if here { ButtonLook::Selected } else { ButtonLook::Plain })
                    .padding(Padding::hv(6.0, 10.0))
                    .on_press(Msg::Pick(e.id))
                    .width(Length::FILL)
                    .name(name(e))
                    .key(u64::from_le_bytes(e.id[..8].try_into().expect("8 bytes"))),
            );
        }
    }
    if !any && !m.list.is_empty() {
        side.push(panel(label("Nothing found").dim()).padding(Padding::hv(10.0, 10.0)));
    }
    let mut all = vec![scroll(column(side).spacing(2.0).width(Length::FILL)).height(Length::FILL).name("Entries")];
    if !m.list.is_empty() {
        all.push(rule());
        all.push(backed_up(m));
    }
    panel(column(all).spacing(10.0).width(Length::FILL).height(Length::FILL))
        .color(t.sidebar)
        .padding(Padding { top: 6.0 + t.top, bottom: 12.0, left: 10.0, right: 10.0 })
        .radius(0.0)
        .width(Length::Fixed(SIDEBAR))
        .height(Length::FILL)
}

/// How old the last backup is, and the way to a new one.
fn backed_up(m: &Model) -> E {
    let (at, since) = m.backed_up;
    // The day alone: it is about days, and there is little room.
    let day = |at| {
        let at = when(at, "");
        match at.split(' ').next() {
            Some("Today") => "today".into(),
            Some("Yesterday") => "yesterday".into(),
            _ => at,
        }
    };
    let (at, since) = match since {
        _ if at == 0 => ("No backup yet".into(), String::new()),
        0 => (day(at), "Nothing changed since".into()),
        1 => (day(at), "1 change since".into()),
        n => (day(at), format!("{n} changes since")),
    };
    let mut words = vec![
        label(if m.backed_up.0 == 0 { at } else { format!("Backed up {at}") }).size(12.0).wrap().width(Length::FILL),
    ];
    if !since.is_empty() {
        words.push(label(since).size(11.0).dim());
    }
    row(vec![column(words).spacing(1.0).width(Length::FILL), press("Back Up…", m.can_back_up().then_some(Msg::BackUp))])
        .spacing(8.0)
        .align(Align::Center)
        .width(Length::FILL)
}

fn name(e: &Entry) -> String {
    if e.name.trim().is_empty() { "Without a name".into() } else { e.name.clone() }
}

/// What the place of an entry is called.
fn place(k: u16) -> &'static str {
    if k == kind::WEB { "Website" } else { "Address" }
}

fn when(secs: u64, never: &str) -> String {
    if secs == 0 {
        return never.into();
    }
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs)).map_or(never.into(), vergence_widgets::files::when)
}

fn entry(m: &Model, e: &Entry, t: &Theme) -> Vec<E> {
    let free = !m.asking();
    let on = |msg: Msg| free.then_some(msg);
    let change = |msg: Msg| (free && !m.read_only).then_some(msg);
    let mut lines = Vec::new();
    if !e.place.is_empty() {
        let mut does = Vec::new();
        if e.kind == kind::WEB && web_link(&e.place).is_some() {
            does.push(press("Open", Some(Msg::Open)));
        }
        lines.push(line(place(e.kind), label(e.place.clone()).dim().wrap(), does));
    }
    if !e.user.is_empty() {
        let copy = press("Copy", Some(Msg::CopyUser)).name("Copy User Name");
        lines.push(line("User name", label(e.user.clone()).dim().wrap(), vec![copy]));
    }
    let shown = m.shown.as_ref();
    let show = || {
        if shown.is_some() { press("Hide", Some(Msg::Hide)) } else { press("Show", on(Msg::Show)) }
    };
    if e.has_password {
        let value = match shown.and_then(|s| s.password.clone()) {
            Some(p) => label(p).mono().wrap().untold().name("Password"),
            None => label("••••••••••••"),
        };
        let copy = press("Copy", on(Msg::CopyPassword)).name("Copy Password");
        lines.push(line("Password", value, vec![show(), copy]));
    } else {
        lines.push(line("Password", label("None").dim(), vec![]));
    }
    let mut all = vec![
        row(vec![
            title(&name(e)).wrap().width(Length::FILL),
            press("Edit", change(Msg::Edit)),
            press("Remove…", change(Msg::Remove)),
        ])
        .spacing(8.0)
        .align(Align::Center)
        .width(Length::FILL),
        card(t, lines),
    ];
    // One line of news, in its place whether there is any or not.
    let said = match shown {
        // What has just happened says more than the seconds left.
        Some(s) if m.note.is_empty() && !m.asking() => {
            let left = s.until.saturating_duration_since(Instant::now()).as_secs_f32().round().max(1.0);
            format!("Hidden again in {left} {}.", if left == 1.0 { "second" } else { "seconds" })
        }
        _ if m.asking() => "Waiting for your answer…".into(),
        _ if m.note.is_empty() && m.read_only => {
            "A newer version wrote this file: it can be read here, and not changed.".into()
        }
        _ => m.note.clone(),
    };
    all.push(small(&said));
    if e.has_note {
        all.push(head("Note"));
        let words = match shown.and_then(|s| s.note.clone()) {
            Some(n) => label(n).wrap().width(Length::FILL).untold().name("Note"),
            None if e.has_password => label("Hidden. Show opens it with the password.").dim(),
            None => label("Hidden.").dim(),
        };
        let mut note = vec![panel(words).padding(Padding::hv(10.0, 0.0)).width(Length::FILL)];
        if !e.has_password {
            note.push(show());
        }
        all.push(card(t, vec![row(note).spacing(8.0).align(Align::Center).width(Length::FILL)]));
    }
    all.push(head("About"));
    let at = |name, secs, never| line(name, label(when(secs, never)).dim(), vec![]);
    all.push(card(
        t,
        vec![
            at("Added", e.made, "Not known"),
            at("Changed", e.changed, "Not known"),
            at("Last used", e.used, "Not yet"),
        ],
    ));
    all
}

fn form(f: &Form, t: &Theme) -> Vec<E> {
    const KINDS: [(u16, &str); 3] = [(kind::WEB, "Website"), (kind::MACHINE, "Computer"), (kind::NOTE, "Other")];
    let typed = |m: fn(String) -> Typed| move |s| Msg::Form(m(s));
    let text = |name: &str, value: &str, m: fn(String) -> Typed| field(value, typed(m)).on_submit(Msg::Save).name(name);
    // Another version's kind stays what it is.
    let chosen = KINDS.iter().position(|(k, _)| *k == f.kind);
    let kinds = choice(KINDS.map(|(_, n)| n.to_string()).to_vec(), chosen, |i| Msg::Form(Typed::Kind(KINDS[i].0)));
    // Another field in a new entry than in one that is changed, so that it
    // takes the keyboard where the one follows the other.
    let first = text("Name", &f.name, Typed::Name);
    let first = if f.id.is_none() { first.key(1).autofocus() } else { first.key(2) };
    let password = match &f.password {
        Some(p) => line(
            "Password",
            text("Password", p, Typed::Password).mono().untold(),
            vec![press(if f.made { "Make Another" } else { "Make One" }, Some(Msg::Form(Typed::Make)))],
        ),
        None => line(
            "Password",
            label("Unchanged").dim(),
            vec![press("Replace", Some(Msg::Form(Typed::Make))).name("Replace Password")],
        ),
    };
    let note = match &f.note {
        Some(doc) => panel(text_area(doc).on_change(Msg::Form(Typed::Note)).name("Note"))
            .color(t.page)
            .edge(t.line, 1.0)
            .padding(4.0)
            .height(Length::Fixed(96.0)),
        None => row(vec![
            label("Unchanged").dim().width(Length::FILL),
            press("Replace", Some(Msg::Form(Typed::ReplaceNote))).name("Replace Note"),
        ])
        .align(Align::Center),
    };
    let mut all = vec![
        title(if f.id.is_some() { "Edit" } else { "New password" }),
        card(
            t,
            vec![
                line("Kind", row(vec![kinds.name("Kind")]), vec![]),
                line("Name", first, vec![]),
                line(place(f.kind), text(place(f.kind), &f.place, Typed::Place), vec![]),
                line("User name", text("User name", &f.user, Typed::User), vec![]),
                password,
                line("Note", note, vec![]),
            ],
        ),
    ];
    if f.made {
        let r = f.recipe;
        let (from, to) = (f32::from(SHORTEST), f32::from(LONGEST));
        let length = slider(from, to, f32::from(r.length), |v| Msg::Form(Typed::Length(v.round() as u8))).step(1.0);
        let of = |on, name: &str, m: Typed| checkbox(on, name).on_press(Msg::Form(m));
        all.push(head("The password made for you"));
        all.push(card(
            t,
            vec![
                line("Length", length.name("Length"), vec![label(r.length.to_string()).dim()]),
                line(
                    "Made of",
                    row(vec![
                        of(r.letters, "Letters", Typed::Letters),
                        of(r.digits, "Digits", Typed::Digits),
                        of(r.symbols, "Symbols", Typed::Symbols),
                    ])
                    .spacing(18.0),
                    vec![],
                ),
            ],
        ));
    }
    let said = if f.saving {
        // At once, unless the prompt asks: a kept secret under another name.
        small("The prompt asks before a saved password gets a new name.")
    } else if f.error.is_empty() {
        small("If the screen locks before you save, what you typed here is lost.")
    } else {
        label(f.error.clone()).color(t.red).wrap().width(Length::FILL)
    };
    let save = button(label(if f.saving { "Saving…" } else { "Save" })).look(ButtonLook::Accent).name("Save");
    all.push(
        row(vec![said, press("Cancel", Some(Msg::Cancel)), if f.saving { save } else { save.on_press(Msg::Save) }])
            .spacing(8.0)
            .align(Align::Center)
            .width(Length::FILL),
    );
    all
}

/// The older copies, one of them to go back to.
fn back(m: &Model, chosen: usize, t: &Theme) -> E {
    let mut all = vec![title("Go back to an older copy")];
    let copies = m.older.as_deref().unwrap_or_default();
    let words = match &m.older {
        Some(o) if o.is_empty() => "There is no older copy yet. One is kept each time something is changed.",
        _ => {
            "A copy is kept each time something is changed. The one you have now is kept too, so you can come back to it."
        }
    };
    all.push(label(words).dim().wrap().width(Length::FILL));
    if !copies.is_empty() {
        let lines = copies.iter().enumerate().map(|(i, c)| {
            let mut words = match i {
                0 => "Before the last change".to_string(),
                1 => "Two changes ago".into(),
                2 => "Three changes ago".into(),
                n => format!("{} changes ago", n + 1),
            };
            if c.other_key {
                words += ". Needs the recovery key you had then";
            }
            let at = when_exactly(c.at);
            let name = format!("{at}. {words}");
            let one = button(column(vec![label(at), label(words).size(11.0).dim()]).spacing(1.0).width(Length::FILL))
                .look(if i == chosen { ButtonLook::Selected } else { ButtonLook::Plain })
                .padding(Padding::hv(6.0, 10.0))
                .on_press(Msg::OldCopy(i))
                .width(Length::FILL)
                .name(name);
            panel(one).padding(Padding::hv(5.0, 0.0)).width(Length::FILL)
        });
        all.push(card(t, lines.collect()));
    }
    let said = if m.asking() {
        "Waiting for your answer…"
    } else if !m.note.is_empty() {
        &m.note
    } else if copies.is_empty() {
        ""
    } else {
        "Your login password is asked for."
    };
    let go = button(label("Go Back…")).look(ButtonLook::Accent).name("Go Back…");
    let free = !m.asking() && chosen < copies.len();
    let buttons = vec![
        small(said),
        press("Cancel", (!m.asking()).then_some(Msg::Cancel)),
        if free { go.on_press(Msg::GoBack) } else { go },
    ];
    all.push(row(buttons).spacing(8.0).align(Align::Center).width(Length::FILL));
    scroll(
        panel(column(all).spacing(14.0).width(Length::FILL))
            .padding(Padding { top: 18.0 + t.top, bottom: 22.0, left: 22.0, right: 22.0 })
            .width(Length::FILL),
    )
    .width(Length::FILL)
    .height(Length::FILL)
}

/// A page with one thing to say, and one to do at most.
fn alone(m: &Model) -> E {
    let newest = m.older.as_ref().map(|o| o.first().map(|c| when_exactly(c.at)));
    let damaged = match &newest {
        None => "The file is damaged. It was left as it is.".to_string(),
        Some(None) => "The file is damaged, and there is no older copy of it here. It was left as it is.".into(),
        Some(Some(at)) => {
            format!(
                "The file is damaged. It was left as it is. Older copies of it are on this computer, the newest: {at}."
            )
        }
    };
    let damaged = [damaged.as_str()];
    let (title, words, go): (&str, &[&str], &str) = match m.page() {
        Page::Waiting | Page::List => return space(),
        Page::NoService => (
            "Your passwords are not there",
            &[
                "The program that keeps them is not running. It starts with your login; this window goes on by itself when \
               it does.",
            ],
            "",
        ),
        Page::Old => (
            "Restart to finish the update",
            &["Vergence was updated, and the program that keeps your passwords is still the one from before."],
            "",
        ),
        Page::NotHere => (
            "Not from here",
            &["Your passwords are for this window as it is installed, started by you at this computer."],
            "",
        ),
        Page::Store(State::None) => (
            "Keep your passwords here",
            &[
                "They are kept in one encrypted file on this computer. It opens with your login password when you log \
                 in, and closes when the screen locks.",
                "You also get a recovery key to write down. It is the only way in if you forget your login password, \
                 and it opens a backup on another computer.",
            ],
            "Start…",
        ),
        Page::Store(State::OtherPassword) => (
            "Your login password was changed",
            &["Your passwords still open with the one you had before. Type that, or your recovery key, and from then \
               on they open with the new one."],
            "Go On…",
        ),
        Page::Store(State::OtherMachine) => (
            "These passwords are from another computer",
            &["Your recovery key opens them here. From then on they open with your login password, and the recovery \
               key stays the same."],
            "Open with Recovery Key…",
        ),
        Page::Store(State::TooNew) => (
            "A newer version keeps these passwords",
            &["The file is from a version of Vergence that is newer than this one. Nothing in it was changed."],
            "",
        ),
        Page::Store(State::Damaged) => (
            "Your passwords could not be read",
            &damaged,
            if matches!(newest, Some(Some(_))) { "Go Back…" } else { "" },
        ),
        Page::Store(State::Trouble) => (
            "Your passwords could not be opened",
            &["The system's log says why. The file was left as it is."],
            "Try Again…",
        ),
        Page::Store(State::Closed | State::Open) => (
            "Your passwords are closed",
            &["They open when you log in or unlock the screen. To open them now, enter your login password."],
            "Open…",
        ),
    };
    // Beside the one button where a backup is the likely thing to have, and in
    // a line where it is not.
    let restore = matches!(m.page(), Page::Store(State::None | State::Damaged)).then(|| {
        let b = button(label("Restore from a Backup…")).name("Restore from a Backup…");
        if m.can_restore() { b.on_press(Msg::Restore) } else { b }
    });
    let also = match (restore.is_none() && m.can_restore(), m.can_go_back()) {
        (true, true) => "Or go back to an older copy, or restore a backup, from the File menu.",
        (true, false) => "Or restore a backup, from the File menu.",
        _ => "",
    };
    let mut all = vec![label(title).size(20.0).weight(700).wrap().align(Align::Center).width(Length::FILL)];
    all.extend(words.iter().map(|w| label(*w).dim().wrap().align(Align::Center).width(Length::FILL)));
    let mut buttons = Vec::new();
    if !go.is_empty() {
        let b = button(label(go)).look(ButtonLook::Accent).name(go);
        buttons.push(if m.asking() { b } else { b.on_press(Msg::Go) });
    }
    buttons.extend(restore);
    if !buttons.is_empty() {
        all.push(row(buttons).spacing(10.0));
        let said = if m.asking() { "Waiting for your answer…" } else { &m.note };
        all.push(small(if said.is_empty() { also } else { said }).align(Align::Center));
    } else if !m.note.is_empty() || !also.is_empty() {
        all.push(small(if m.note.is_empty() { also } else { &m.note }).align(Align::Center));
    }
    let middle = column(all).spacing(16.0).align(Align::Center).width(Length::Fixed(460.0));
    panel(middle).align_x(Align::Center).align_y(Align::Center).padding(20.0).width(Length::FILL).height(Length::FILL)
}
