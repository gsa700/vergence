//! Layout, input, focus and meaning, with text measured by a stand-in:
//! every character half its size wide.

use super::*;
use vergence_scene::Rect;
use vergence_ui::{Button as MouseButton, Modifiers, sym, touch::Phase};

struct Fixed;

impl Measure for Fixed {
    fn width(&mut self, size: f32, _: Weight, text: &str) -> f32 {
        text.chars().count() as f32 * size * 0.5
    }

    fn line(&mut self, size: f32, _: Weight) -> (f32, f32) {
        (size * 0.8, size * 1.25)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Msg {
    A,
    B,
    C,
    Toggle(bool),
    Value(f32),
    Done,
    Text(String),
    Submit,
    Pick(usize),
    Touched(Touch),
}

fn laid(root: Element<Msg>, w: f32, h: f32) -> Ui<Msg> {
    let mut ui = Ui::new();
    ui.layout(root, w, h, &mut Fixed, 10.0);
    ui
}

/// The bounds of the widgets with a meaning, by name.
fn bounds(ui: &Ui<Msg>, name: &str) -> Rect {
    ui.meaning()
        .into_iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("no {name:?} in\n{}", ui.meaning_text()))
        .bounds
}

fn press(ui: &mut Ui<Msg>, x: f32, y: f32, pressed: bool) -> Vec<Msg> {
    ui.input(&Input::Button { button: MouseButton::Left, pressed, x, y, modifiers: Modifiers::default() }).messages
}

fn key(ui: &mut Ui<Msg>, sym: u32, shift: bool) -> Vec<Msg> {
    let modifiers = Modifiers { shift, ..Modifiers::default() };
    let r = ui
        .input(&Input::Key { code: 0, sym, text: None, pressed: true, repeat: false, composing: false, modifiers })
        .messages;
    ui.input(&Input::Key { code: 0, sym, text: None, pressed: false, repeat: false, composing: false, modifiers });
    r
}

#[test]
fn a_row_shares_its_width() {
    // 100 wide: a fixed 20, a label of 4 characters at 10 (20 wide), and two
    // fills weighted 1 and 2 sharing what is left (100 - 20 - 20 - 3 gaps of 4 = 48).
    let ui = laid(
        row(vec![
            space().width(Length::Fixed(20.0)),
            label("abcd"),
            label("one").width(Length::Fill(1)),
            label("two").width(Length::Fill(2)),
        ])
        .spacing(4.0)
        .width(Length::FILL),
        100.0,
        50.0,
    );
    assert_eq!(bounds(&ui, "abcd"), Rect::new(24.0, 0.0, 20.0, 13.0));
    assert_eq!(bounds(&ui, "one"), Rect::new(48.0, 0.0, 16.0, 13.0));
    assert_eq!(bounds(&ui, "two"), Rect::new(68.0, 0.0, 32.0, 13.0));
}

#[test]
fn a_column_centers_and_fills() {
    let ui = laid(
        column(vec![label("top"), space().height(Length::FILL), label("bottom")])
            .align(Align::Center)
            .width(Length::FILL)
            .height(Length::FILL),
        100.0,
        100.0,
    );
    assert_eq!(bounds(&ui, "top"), Rect::new(43.0, 0.0, 15.0, 13.0));
    assert_eq!(bounds(&ui, "bottom"), Rect::new(35.0, 87.0, 30.0, 13.0), "the space takes the rest");
}

#[test]
fn a_row_s_children_on_its_middle() {
    let ui = laid(row(vec![label("big").size(20.0), label("small")]).align(Align::Center), 200.0, 50.0);
    assert_eq!(bounds(&ui, "big").h, 25.0);
    assert_eq!(bounds(&ui, "small"), Rect::new(30.0, 6.0, 25.0, 13.0));
}

#[test]
fn rows_and_columns_pad_as_panels_do() {
    // The same 100 as a_row_shares_its_width less 8 each side: 84 to share,
    // the fills' 32 split 1:2.
    let ui = laid(
        row(vec![
            space().width(Length::Fixed(20.0)),
            label("abcd"),
            label("one").width(Length::Fill(1)),
            label("two").width(Length::Fill(2)),
        ])
        .spacing(4.0)
        .padding(Padding::hv(5.0, 8.0))
        .width(Length::FILL),
        100.0,
        50.0,
    );
    assert_eq!(bounds(&ui, "abcd"), Rect::new(32.0, 5.0, 20.0, 13.0));
    assert_eq!(bounds(&ui, "two").x + bounds(&ui, "two").w, 92.0, "the last child ends inside the padding");
    // A shrinking row is as big as its children and its padding: the label
    // after it starts below both.
    let ui = laid(column(vec![row(vec![label("ab")]).padding(6.0), label("next")]), 100.0, 100.0);
    assert_eq!(bounds(&ui, "ab"), Rect::new(6.0, 6.0, 10.0, 13.0));
    assert_eq!(bounds(&ui, "next").y, 25.0);
    let ui = laid(column(vec![label("top")]).padding(Padding::hv(3.0, 4.0)), 100.0, 100.0);
    assert_eq!(bounds(&ui, "top"), Rect::new(4.0, 3.0, 15.0, 13.0));
}

#[test]
fn panels_pad_and_pages_keep_readable() {
    let ui = laid(panel(label("inside")).padding(Padding::hv(5.0, 8.0)), 300.0, 300.0);
    assert_eq!(bounds(&ui, "inside"), Rect::new(8.0, 5.0, 30.0, 13.0));
    let ui = laid(column(vec![label("x").width(Length::FILL)]).width(Length::FILL).max_width(120.0), 300.0, 300.0);
    assert_eq!(bounds(&ui, "x").w, 120.0);
}

#[test]
fn text_wraps_at_its_width() {
    let ui = laid(label("one two three four").wrap().width(Length::Fixed(50.0)), 300.0, 300.0);
    let m = &ui.meaning()[0];
    // "one two three" would be 65 wide: "one two", then "three four" (exactly 50).
    assert_eq!((m.bounds.w, m.bounds.h), (50.0, 25.0), "two lines of 12.5: {}", ui.meaning_text());
    assert_eq!(m.name, "one two three four");
}

#[test]
fn a_word_wider_than_its_line_is_broken() {
    // 5 across a character: 10 of them on a line of 50.
    let ui = laid(label("an abcdefghijklmnopqrstuvwxy end").wrap().width(Length::Fixed(50.0)), 300.0, 300.0);
    // "an", two whole lines of the word, then what is left of it and "end".
    assert_eq!(ui.meaning()[0].bounds.h, 50.0, "{}", ui.meaning_text());
    // Where there is no room at all it is left whole.
    let ui = laid(label("abcdefghij").wrap().width(Length::Fixed(4.0)), 300.0, 300.0);
    assert_eq!(ui.meaning()[0].bounds.h, 13.0, "{}", ui.meaning_text());
}

/// Counts how much text a layout measures (the License page regression).
struct Counting(usize);

impl Measure for Counting {
    fn width(&mut self, size: f32, _: Weight, text: &str) -> f32 {
        self.0 += text.chars().count();
        text.chars().count() as f32 * size * 0.5
    }

    fn line(&mut self, size: f32, _: Weight) -> (f32, f32) {
        (size * 0.8, size * 1.25)
    }
}

#[test]
fn a_long_wrapped_text_is_measured_about_once() {
    // 2,000 words in a label, three containers deep, as on a settings page. Line
    // breaking used to re-measure the line so far for every word, again for every
    // time a container measured it: the License page took 6 s.
    let text = vec!["word"; 2000].join(" ");
    let page: Element<Msg> = column(vec![
        panel(
            column(vec![panel(label(text.clone()).wrap().width(Length::FILL)).width(Length::FILL)]).width(Length::FILL),
        )
        .width(Length::FILL),
    ])
    .width(Length::FILL);
    let mut counting = Counting(0);
    let mut ui = Ui::new();
    ui.layout(page, 300.0, 300.0, &mut counting, 10.0);
    // Linear: the natural width once whole, then, for each width the containers
    // try (two here), each word once and each finished line once (about 3.6x
    // the text). Quadratic line breaking would be millions here.
    assert!(counting.0 < 5 * text.len(), "measured {} characters for a text of {}", counting.0, text.len());
    // And the lines are what they were: 300 / 5 per char = 60 chars, so 12 words ("word " x 12 = 59).
    let m = &ui.meaning()[0];
    assert_eq!(m.bounds.h, ((2000.0f32 / 12.0).ceil() * 12.5).ceil(), "{}", ui.meaning_text());
}

#[test]
fn a_choice_of_many_is_measured_once() {
    // Every installed font, in a row's row, as on the settings app's fonts page:
    // each box around it asks for its size more than once.
    let fonts: Vec<String> = (0..250).map(|i| format!("Font family {i:03}")).collect();
    let text: usize = fonts.iter().map(|f| f.len()).sum();
    let mut page: Element<Msg> = row(vec![choice(fonts, Some(0), |_| Msg::A).width(Length::Fixed(20.0))]);
    for _ in 0..4 {
        page = column(vec![panel(page).width(Length::FILL)]).width(Length::FILL);
    }
    let mut counting = Counting(0);
    let mut ui = Ui::new();
    ui.layout(page, 300.0, 300.0, &mut counting, 10.0);
    assert!(counting.0 < 2 * text, "measured {} characters for options of {text}", counting.0);
}

#[test]
fn meaning_links_each_widget_to_its_nearest_meaningful_ancestor() {
    // A scroll area holding a column (no meaning of its own) of a label and a
    // button whose text is its name: both point at the scroll area; the
    // scroll area at the window (0). Ids are the widgets' own, stable.
    let page = || {
        scroll(column(vec![label("Hello"), button(label("Save")).on_press(Msg::A)]).width(Length::FILL)).name("Page")
    };
    let ui = laid(page(), 300.0, 200.0);
    let m = ui.meaning();
    let roles: Vec<&str> = m.iter().map(|m| m.role).collect();
    assert_eq!(roles, vec!["scroll area", "label", "button"], "{}", ui.meaning_text());
    assert_eq!(m[0].parent, 0);
    assert_eq!((m[1].parent, m[2].parent), (m[0].id, m[0].id));
    assert!(m.iter().all(|x| x.id != 0));
    let again = laid(page(), 300.0, 200.0).meaning();
    assert_eq!(m.iter().map(|x| x.id).collect::<Vec<_>>(), again.iter().map(|x| x.id).collect::<Vec<_>>(), "stable");
}

fn two_buttons() -> Element<Msg> {
    row(vec![button(label("A")).on_press(Msg::A), button(label("B")).on_press(Msg::B), button(label("off"))])
        .spacing(10.0)
}

#[test]
fn a_press_says_where_its_button_is() {
    // A menu a button opens hangs from the button, wherever on it the press
    // was (Navigate's bookmark folders).
    let mut ui = laid(two_buttons(), 300.0, 100.0);
    let b = bounds(&ui, "B");
    let at = |ui: &mut Ui<Msg>, x: f32, pressed: bool| {
        ui.input(&Input::Button {
            button: MouseButton::Left,
            pressed,
            x,
            y: b.y + 3.0,
            modifiers: Modifiers::default(),
        })
    };
    at(&mut ui, b.x + b.w - 2.0, true);
    let r = at(&mut ui, b.x + b.w - 2.0, false);
    assert_eq!(r.messages, vec![Msg::B]);
    assert_eq!(r.from, Some((b.x, b.y, b.w, b.h)));
    // A press that sends nothing says nothing.
    at(&mut ui, 299.0, true);
    assert_eq!(at(&mut ui, 299.0, false).from, None);
}

#[test]
fn pages_removed_are_the_one_named_or_a_sites() {
    let gone = |page| crate::removed(page, "", "example.org");
    assert!(
        gone("https://example.org/a") && gone("http://www.Example.org:8080/") && gone("https://me@a.example.org?q")
    );
    assert!(!gone("https://notexample.org/") && !gone("https://example.org.evil.example/"));
    assert!(!gone("https://a.example/example.org") && !gone("file:///example.org"));
    assert!(crate::removed("http://[::1]:80/", "", "::1"));
    assert!(crate::removed("https://a.example/1", "https://a.example/1", ""));
    assert!(!crate::removed("https://a.example/12", "https://a.example/1", "a.example"));
    assert!(!crate::removed("https://a.example/", "", ""), "neither named: none");
}

#[test]
fn a_drag_is_told_the_item_and_where_on_it() {
    let item =
        |name: &str, m: Msg| button(label(name)).name(name).on_press(Msg::Done).on_menu(m).height(Length::Fixed(20.0));
    let page = |edge| {
        crate::panel(
            crate::scroll(
                column(vec![item("one", Msg::A).drop_line(edge), item("two", Msg::B)]).spacing(4.0).width(Length::FILL),
            )
            .width(Length::FILL)
            .height(Length::FILL),
        )
        .on_drop(Msg::C)
        .width(Length::FILL)
        .height(Length::FILL)
    };
    let ui = laid(page(None), 100.0, 200.0);
    let (one, two) = (bounds(&ui, "one"), bounds(&ui, "two"));
    let at = |x: f32, y: f32| ui.drop_at(x, y).map(|(_, on)| (on.message, on.across, on.down));
    assert_eq!(at(one.x, one.y + 5.0), Some((Msg::A, 0.0, 0.25)));
    assert_eq!(at(two.x + two.w / 2.0, two.y + 15.0), Some((Msg::B, 0.5, 0.75)));
    // The gap is its nearest item's edge; far below them, the ground.
    assert_eq!(at(one.x, one.y + one.h + 1.0), Some((Msg::A, 0.0, 1.0)));
    assert_eq!(at(two.x, two.y - 1.0), Some((Msg::B, 0.0, 0.0)));
    assert_eq!(at(two.x, two.y + two.h + 50.0).map(|a| a.0), Some(Msg::C));
    assert_eq!(at(500.0, 5.0), None);

    // The line, along the edge asked for and inside what can be seen.
    let line = |edge| {
        let mut ui = laid(page(edge), 100.0, 200.0);
        let mut scene = Scene::new(100.0, 200.0);
        let before = {
            let mut s = Scene::new(100.0, 200.0);
            laid(page(None), 100.0, 200.0).draw(&mut s, &mut vergence_text::Fonts::system(), &Theme::default());
            s.commands.len()
        };
        ui.draw(&mut scene, &mut vergence_text::Fonts::system(), &Theme::default());
        scene.commands.len() - before
    };
    assert_eq!((line(None), line(Some(crate::Edge::Top)), line(Some(crate::Edge::Bottom))), (0, 1, 1));
}

#[test]
fn a_button_held_or_right_clicked_opens_its_menu() {
    let page = || {
        row(vec![
            button(label("Back")).on_press(Msg::A).on_menu(Msg::B).menu_on_hold(),
            button(label("Plain")).on_press(Msg::C),
        ])
        .spacing(10.0)
    };
    let mut ui = laid(page(), 300.0, 100.0);
    let b = bounds(&ui, "Back");
    let (x, y) = center(b);
    let from = Some((b.x, b.y, b.w, b.h));
    // Clicked: its press alone.
    ui.input(&Input::PointerMoved { x, y });
    assert!(press(&mut ui, x, y, true).is_empty());
    assert!(ui.menu_waits());
    assert_eq!(press(&mut ui, x, y, false), vec![Msg::A]);
    assert!(!ui.menu_waits());
    assert!(ui.hold_menu().messages.is_empty(), "let go of: nothing is held");
    // Held: its menu, and letting go presses nothing.
    press(&mut ui, x, y, true);
    let r = ui.hold_menu();
    assert_eq!((r.messages, r.from), (vec![Msg::B], from));
    assert!(press(&mut ui, x, y, false).is_empty());
    // Held and pulled off it: no menu.
    press(&mut ui, x, y, true);
    ui.input(&Input::PointerMoved { x: 299.0, y: 99.0 });
    assert!(ui.hold_menu().messages.is_empty());
    press(&mut ui, 299.0, 99.0, false);
    // A right click, and where the button is.
    let r =
        ui.input(&Input::Button { button: MouseButton::Right, pressed: true, x, y, modifiers: Modifiers::default() });
    assert_eq!((r.messages, r.from), (vec![Msg::B], from));
    // From the keyboard: Down or the Menu key on it; not on another button.
    key(&mut ui, sym::TAB, false);
    assert_eq!(key(&mut ui, sym::DOWN, false), vec![Msg::B]);
    assert_eq!(key(&mut ui, sym::MENU, false), vec![Msg::B]);
    key(&mut ui, sym::TAB, false);
    assert!(key(&mut ui, sym::DOWN, false).is_empty());
    let (x, y) = center(bounds(&ui, "Plain"));
    press(&mut ui, x, y, true);
    assert!(!ui.menu_waits());
}

#[test]
fn a_click_is_judged_where_it_happened() {
    let mut ui = laid(two_buttons(), 300.0, 100.0);
    let a = bounds(&ui, "A");
    let b = bounds(&ui, "B");
    let (ax, ay) = (a.x + 3.0, a.y + 3.0);
    // The pointer is reported over B, but the press and release came over A.
    ui.input(&Input::PointerMoved { x: b.x + 2.0, y: b.y + 2.0 });
    assert!(press(&mut ui, ax, ay, true).is_empty());
    assert_eq!(press(&mut ui, ax, ay, false), vec![Msg::A]);
    // Pressed on A, let go on B: nothing.
    press(&mut ui, ax, ay, true);
    assert!(press(&mut ui, b.x + 2.0, b.y + 2.0, false).is_empty());
    // A button that is off takes nothing.
    let off = bounds(&ui, "off");
    press(&mut ui, off.x + 2.0, off.y + 2.0, true);
    assert!(press(&mut ui, off.x + 2.0, off.y + 2.0, false).is_empty());
}

#[test]
fn a_rows_own_button_shows_and_takes_clicks_only_on_hover() {
    // Two rows, each a button with its own small button at the end, shown on hover.
    let rows = || {
        column(vec![
            button(row(vec![
                label("one").width(Length::FILL),
                button(label("x")).on_press(Msg::B).name("x1").shown_on_hover(),
            ]))
            .on_press(Msg::A)
            .name("row1")
            .width(Length::FILL),
            button(row(vec![
                label("two").width(Length::FILL),
                button(label("x")).on_press(Msg::C).name("x2").shown_on_hover(),
            ]))
            .on_press(Msg::A)
            .name("row2")
            .width(Length::FILL),
        ])
        .spacing(4.0)
    };
    let mut ui = laid(rows(), 300.0, 100.0);
    let (x1, x2) = (bounds(&ui, "x1"), bounds(&ui, "x2"));
    // It keeps its room, so nothing moves when it shows.
    assert!(x1.w > 0.0 && x2.w > 0.0);
    // The pointer on neither row: neither shows.
    ui.input(&Input::PointerMoved { x: 1.0, y: 99.0 });
    assert!(!ui.shown_named("x1") && !ui.shown_named("x2"));
    // On row 1's words: x1 shows, x2 does not; a click on x1 is x1's, not the row's.
    ui.input(&Input::PointerMoved { x: 2.0, y: x1.y + 2.0 });
    assert!(ui.shown_named("x1") && !ui.shown_named("x2"));
    ui.input(&Input::PointerMoved { x: x1.x + 2.0, y: x1.y + 2.0 });
    assert!(ui.shown_named("x1"), "still shown with the pointer on it");
    assert!(press(&mut ui, x1.x + 2.0, x1.y + 2.0, true).is_empty());
    assert_eq!(press(&mut ui, x1.x + 2.0, x1.y + 2.0, false), vec![Msg::B]);
    // Where x2 is, while hidden, a click is its row's: it never takes one unseen.
    ui.input(&Input::PointerMoved { x: 1.0, y: 99.0 });
    let pressed = {
        press(&mut ui, x2.x + 2.0, x2.y + 2.0, true);
        press(&mut ui, x2.x + 2.0, x2.y + 2.0, false)
    };
    assert_eq!(pressed, vec![Msg::A]);
    // The pointer gone from the window: none shows.
    ui.input(&Input::PointerLeft);
    assert!(!ui.shown_named("x1") && !ui.shown_named("x2"));
}

#[test]
fn a_finger_taps() {
    let mut ui = laid(two_buttons(), 300.0, 100.0);
    let b = bounds(&ui, "B");
    let at = |id, phase| Input::Touch { id, phase, x: b.x + 4.0, y: b.y + 4.0 };
    ui.input(&at(7, Phase::Down));
    assert_eq!(ui.input(&at(7, Phase::Up)).messages, vec![Msg::B]);
    ui.input(&at(8, Phase::Down));
    assert!(ui.input(&at(8, Phase::Cancelled)).messages.is_empty(), "taken back by the system");
}

#[test]
fn a_field_that_asks_for_the_keyboard_gets_it_when_it_appears() {
    let mut ui = laid(column(vec![two_buttons()]), 300.0, 100.0);
    assert_eq!(ui.focused(), None);
    let with_field = || column(vec![two_buttons(), field("", |_| Msg::C).autofocus().name("Password")]);
    ui.layout(with_field(), 300.0, 100.0, &mut Fixed, 13.0);
    let id = ui.focused().expect("the new field has the keyboard");
    // Once there, it does not take the keyboard back on every frame.
    key(&mut ui, sym::TAB, false);
    assert_ne!(ui.focused(), Some(id));
    ui.layout(with_field(), 300.0, 100.0, &mut Fixed, 13.0);
    assert_ne!(ui.focused(), Some(id));
    // In the place of something else, it is new there.
    let mut ui = laid(column(vec![two_buttons(), label("Password")]), 300.0, 100.0);
    ui.layout(with_field(), 300.0, 100.0, &mut Fixed, 13.0);
    assert!(ui.focused().is_some());
}

#[test]
fn a_name_offered_in_a_field_that_asks_for_the_keyboard_is_replaced_by_typing() {
    let mut ui = laid(column(vec![two_buttons()]), 300.0, 100.0);
    ui.layout(
        column(vec![two_buttons(), field("New folder", Msg::Text).autofocus().name("Name")]),
        300.0,
        100.0,
        &mut Fixed,
        13.0,
    );
    assert_eq!(type_text(&mut ui, "x"), vec![Msg::Text("x".into())]);
}

#[test]
fn tab_walks_the_controls_and_enter_presses() {
    let mut ui = laid(column(vec![two_buttons(), button(label("C")).on_press(Msg::C)]), 300.0, 100.0);
    assert_eq!(ui.focused(), None);
    key(&mut ui, sym::TAB, false);
    assert_eq!(key(&mut ui, sym::RETURN, false), vec![Msg::A]);
    key(&mut ui, sym::TAB, false);
    key(&mut ui, sym::TAB, false);
    assert_eq!(key(&mut ui, ' ' as u32, false), vec![Msg::C], "the button that is off is passed over");
    key(&mut ui, sym::TAB, false);
    assert_eq!(key(&mut ui, sym::RETURN, false), vec![Msg::A], "round again");
    key(&mut ui, sym::TAB, true);
    assert_eq!(key(&mut ui, sym::RETURN, false), vec![Msg::C], "and back");
    assert!(ui.meaning().iter().any(|m| m.name == "C" && m.states == vec!["focused"]));
}

#[test]
fn shift_tab_goes_back_as_the_keyboard_sends_it() {
    // With Shift held a layout gives ISO_Left_Tab, not Tab.
    let mut ui = laid(column(vec![two_buttons(), button(label("C")).on_press(Msg::C)]), 300.0, 100.0);
    key(&mut ui, sym::TAB, false);
    assert_eq!(key(&mut ui, sym::BACK_TAB, true), vec![]);
    assert_eq!(key(&mut ui, sym::RETURN, false), vec![Msg::C], "back round the start to the last");
    // And outdents in a text area, where Tab indents.
    let doc = crate::TextDoc::new("    a");
    let mut ui = laid(column(vec![crate::text_area(&doc).on_change(Msg::A)]), 300.0, 100.0);
    key(&mut ui, sym::TAB, false);
    key(&mut ui, sym::BACK_TAB, true);
    assert_eq!(doc.borrow().text(), "a");
}

#[test]
fn the_keypads_arrows_and_home_are_the_main_blocks() {
    // Num Lock off: the keypad sends symbols of its own for these keys.
    const KP_HOME: u32 = 0xff95;
    const KP_RIGHT: u32 = 0xff98;
    const KP_DELETE: u32 = 0xff9f;
    let mut ui = laid(form(""), 300.0, 100.0);
    key(&mut ui, sym::TAB, false);
    type_text(&mut ui, "abc");
    ui.layout(form("abc"), 300.0, 100.0, &mut Fixed, 10.0);
    key(&mut ui, KP_HOME, false);
    key(&mut ui, KP_RIGHT, false);
    assert_eq!(key(&mut ui, KP_DELETE, false), vec![Msg::Text("ac".into())], "Home, Right, Delete from the keypad");
}

#[test]
fn enter_in_a_dialog_presses_the_button_marked_for_it() {
    // Going ahead (A) and the safe answer (B), which takes Enter.
    let mut ui = laid(
        row(vec![button(label("Forget")).on_press(Msg::A), button(label("Cancel")).on_press(Msg::B).takes_enter()]),
        300.0,
        100.0,
    );
    assert_eq!(ui.press_enter().map(|r| r.messages), Some(vec![Msg::B]));
    // None marked: Enter presses nothing.
    let mut ui = laid(row(vec![button(label("Forget")).on_press(Msg::A)]), 300.0, 100.0);
    assert!(ui.press_enter().is_none());
}

#[test]
fn ctrl_tab_is_the_way_out_of_a_text_area() {
    let doc = crate::TextDoc::new("a");
    let mut ui =
        laid(column(vec![crate::text_area(&doc).on_change(Msg::A), button(label("B")).on_press(Msg::B)]), 300.0, 100.0);
    key(&mut ui, sym::TAB, false);
    assert!(ui.in_text_area());
    // Tab is the text's own there: it goes into the text.
    key(&mut ui, sym::TAB, false);
    assert!(ui.in_text_area(), "Tab does not leave it");
    let mut r = Response::default();
    ui.focus_step(false, &mut r);
    assert!(!ui.in_text_area(), "the step Ctrl+Tab takes does");
    assert_eq!(key(&mut ui, sym::RETURN, false), vec![Msg::B]);
}

#[test]
fn the_keypads_enter_is_enter() {
    // A focused button.
    let mut ui = laid(column(vec![two_buttons()]), 300.0, 100.0);
    key(&mut ui, sym::TAB, false);
    assert_eq!(key(&mut ui, sym::KP_ENTER, false), vec![Msg::A]);
    // A field's submit.
    let mut ui = laid(form("teh"), 300.0, 100.0);
    key(&mut ui, sym::TAB, false);
    assert_eq!(key(&mut ui, sym::KP_ENTER, false), vec![Msg::Submit]);
    // A line of a field's menu.
    let r = bounds(&ui, "Accent");
    let (x, y) = (r.x + r.w - 4.0, r.y + r.h / 2.0);
    ui.input(&Input::Button { button: MouseButton::Right, pressed: true, x, y, modifiers: Modifiers::default() });
    assert_eq!(ui.field_menu_labels().expect("a menu")[0], "the");
    assert_eq!(key(&mut ui, sym::KP_ENTER, false), vec![Msg::Text("the".into())]);
    assert!(ui.field_menu_labels().is_none());
}

#[test]
fn every_widget_has_its_own_id() {
    let ui = laid(
        column(vec![
            row(vec![button(label("A")).on_press(Msg::A), button(label("B")).on_press(Msg::B)]),
            panel(label("x")),
        ]),
        300.0,
        100.0,
    );
    let mut ids: Vec<Id> = ui.ids();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n);
}

#[test]
fn what_is_remembered_follows_the_key() {
    let list = |order: &[(u64, &str, Msg)]| {
        column(order.iter().map(|(k, n, m)| button(label(*n)).on_press(m.clone()).key(*k)).collect())
    };
    let mut ui = laid(list(&[(1, "one", Msg::A), (2, "two", Msg::B)]), 300.0, 100.0);
    key(&mut ui, sym::TAB, false);
    key(&mut ui, sym::TAB, false);
    // "two" has the focus; the list is built again in the other order.
    ui.layout(list(&[(2, "two", Msg::B), (1, "one", Msg::A)]), 300.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(key(&mut ui, sym::RETURN, false), vec![Msg::B]);
    // Gone from the tree: the focus goes with it.
    ui.layout(list(&[(1, "one", Msg::A)]), 300.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(ui.focused(), None);
}

#[test]
fn the_meaning_of_a_page() {
    let page = column(vec![
        label("Appearance").size(20.0),
        rule(),
        row(vec![
            label("Accent"),
            button(label("\u{2715}")).name("No accent").on_press(Msg::A),
            button(label("Apply")),
        ]),
    ]);
    let ui = laid(page, 300.0, 200.0);
    let text = ui.meaning_text();
    let lines: Vec<&str> = text.lines().map(|l| l.split(" at ").next().unwrap_or("")).collect();
    assert_eq!(
        lines,
        vec![
            "label \"Appearance\"",
            "separator \"\"",
            "label \"Accent\"",
            "button \"No accent\"",
            "button \"Apply\" [off]"
        ],
        "{text}"
    );
}

#[test]
fn drawn_through_the_cpu_renderer() {
    use vergence_render::Cpu;
    use vergence_text::db::FontDb;
    let theme = Theme::default();
    let mut fonts = Fonts::new(FontDb::default());
    let mut ui = laid(
        column(vec![
            button(space().width(Length::Fixed(40.0)).height(Length::Fixed(20.0)))
                .padding(0.0)
                .on_press(Msg::A)
                .look(ButtonLook::Chosen),
        ]),
        100.0,
        100.0,
    );
    let shot = |ui: &mut Ui<Msg>, fonts: &mut Fonts| {
        let mut scene = Scene::new(100.0, 100.0);
        ui.draw(&mut scene, fonts, &theme);
        Cpu::new().render(&scene, fonts, 2.0, theme.page).expect("renders")
    };
    let p = shot(&mut ui, &mut fonts);
    let a = theme.accent;
    assert_eq!(p.pixel(40, 20), [a.r, a.g, a.b, 255], "the button, at scale 2");
    assert_eq!(p.pixel(90, 20), [theme.page.r, theme.page.g, theme.page.b, 255]);
    // The ring shows only after Tab.
    assert_eq!(p.pixel(40, 43), [theme.page.r, theme.page.g, theme.page.b, 255]);
    key(&mut ui, sym::TAB, false);
    let p = shot(&mut ui, &mut fonts);
    assert_eq!(p.pixel(40, 43), [a.r, a.g, a.b, 255], "the focus ring below it");
}

fn type_text(ui: &mut Ui<Msg>, text: &str) -> Vec<Msg> {
    let mut out = Vec::new();
    for c in text.chars() {
        out.extend(
            ui.input(&Input::Key {
                code: 0,
                sym: c as u32,
                text: Some(c.to_string()),
                pressed: true,
                repeat: false,
                composing: false,
                modifiers: Modifiers::default(),
            })
            .messages,
        );
    }
    out
}

fn chord(ui: &mut Ui<Msg>, c: char, ctrl: bool) -> Response<Msg> {
    let modifiers = Modifiers { ctrl, ..Modifiers::default() };
    ui.input(&Input::Key {
        code: 0,
        sym: c as u32,
        text: None,
        pressed: true,
        repeat: false,
        composing: false,
        modifiers,
    })
}

fn center(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn click(ui: &mut Ui<Msg>, x: f32, y: f32) -> Vec<Msg> {
    let mut m = press(ui, x, y, true);
    m.extend(press(ui, x, y, false));
    m
}

#[test]
fn a_switch_flips() {
    let page = |on: bool| {
        column(vec![switch(on, Msg::Toggle).name("Repeat"), switch(on, Msg::Toggle).name("Fixed").disabled()])
    };
    let mut ui = laid(page(false), 300.0, 100.0);
    let (x, y) = center(bounds(&ui, "Repeat"));
    assert_eq!(click(&mut ui, x, y), vec![Msg::Toggle(true)]);
    ui.layout(page(true), 300.0, 100.0, &mut Fixed, 10.0);
    key(&mut ui, sym::TAB, false);
    assert_eq!(key(&mut ui, ' ' as u32, false), vec![Msg::Toggle(false)]);
    let (x, y) = center(bounds(&ui, "Fixed"));
    assert!(click(&mut ui, x, y).is_empty(), "one that cannot be changed");
    let m = ui.meaning();
    assert_eq!((m[0].value.as_deref(), m[1].states.clone()), (Some("on"), vec!["off"]));
}

#[test]
fn a_slider_is_dragged_and_keyed() {
    let mut ui = laid(
        column(vec![
            slider(0.0, 100.0, 50.0, Msg::Value)
                .step(10.0)
                .on_release(Msg::Done)
                .width(Length::Fixed(116.0))
                .name("Delay"),
        ]),
        300.0,
        100.0,
    );
    let r = bounds(&ui, "Delay");
    // The thumb travels 100 points, from 8 in (its radius).
    let y = r.y + r.h / 2.0;
    assert_eq!(press(&mut ui, r.x + 8.0 + 23.0, y, true), vec![Msg::Value(20.0)], "kept to the step");
    ui.input(&Input::PointerMoved { x: r.x + 8.0 + 77.0, y });
    let moved = ui.input(&Input::PointerMoved { x: r.x + 500.0, y }).messages;
    assert_eq!(moved, vec![Msg::Value(100.0)], "held at the end");
    assert_eq!(press(&mut ui, r.x + 500.0, y, false), vec![Msg::Done]);
    // The keys: from the value the program gave (50).
    assert_eq!(key(&mut ui, sym::RIGHT, false), vec![Msg::Value(60.0), Msg::Done]);
    assert_eq!(key(&mut ui, sym::HOME, false), vec![Msg::Value(0.0), Msg::Done]);
    // A finger drags it too.
    let f = |phase, x| Input::Touch { id: 1, phase, x, y };
    assert_eq!(ui.input(&f(Phase::Down, r.x + 8.0)).messages, vec![Msg::Value(0.0)]);
    assert_eq!(ui.input(&f(Phase::Moved, r.x + 8.0 + 40.0)).messages, vec![Msg::Value(40.0)]);
    assert_eq!(ui.input(&f(Phase::Up, r.x + 8.0 + 40.0)).messages, vec![Msg::Done]);
}

#[test]
fn a_slider_that_stops_at_its_marks() {
    let page = |v: f32| {
        column(vec![
            slider(0.0, 100.0, v, Msg::Value)
                .marks(vec![10.0, 25.0, 50.0, 90.0])
                .stops_only()
                .on_release(Msg::Done)
                .width(Length::Fixed(116.0))
                .name("Scale"),
        ])
    };
    let mut ui = laid(page(50.0), 300.0, 100.0);
    let r = bounds(&ui, "Scale");
    let y = r.y + r.h / 2.0;
    assert_eq!(press(&mut ui, r.x + 8.0 + 33.0, y, true), vec![Msg::Value(25.0)], "the nearest mark");
    let moved = ui.input(&Input::PointerMoved { x: r.x + 8.0 + 72.0, y }).messages;
    assert_eq!(moved, vec![Msg::Value(90.0)]);
    assert_eq!(press(&mut ui, r.x + 8.0 + 72.0, y, false), vec![Msg::Done]);
    // The keys go mark to mark, from the value the program gave.
    assert_eq!(key(&mut ui, sym::RIGHT, false), vec![Msg::Value(90.0), Msg::Done]);
    assert_eq!(key(&mut ui, sym::LEFT, false), vec![Msg::Value(25.0), Msg::Done]);
    assert_eq!(key(&mut ui, sym::HOME, false), vec![Msg::Value(10.0), Msg::Done]);
    assert_eq!(key(&mut ui, sym::PAGE_UP, false), vec![Msg::Value(90.0), Msg::Done], "held at the last");
    // A value between marks (saved before) goes to the next one each way.
    ui.layout(page(40.0), 300.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(key(&mut ui, sym::RIGHT, false), vec![Msg::Value(50.0), Msg::Done]);
    assert_eq!(key(&mut ui, sym::LEFT, false), vec![Msg::Value(25.0), Msg::Done]);
}

fn form(text: &str) -> Element<Msg> {
    column(vec![
        field(text, Msg::Text).on_submit(Msg::Submit).name("Accent"),
        field("hunter2", Msg::Text).secret().name("Password"),
    ])
}

#[test]
fn typing_into_a_field() {
    let mut ui = laid(form(""), 300.0, 100.0);
    key(&mut ui, sym::TAB, false);
    // Keys that come before the tree is built again are not lost.
    assert_eq!(type_text(&mut ui, "#ab"), vec![Msg::Text("#".into()), Msg::Text("#a".into()), Msg::Text("#ab".into())]);
    ui.layout(form("#ab"), 300.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(key(&mut ui, sym::BACKSPACE, false), vec![Msg::Text("#a".into())]);
    key(&mut ui, sym::LEFT, false);
    assert_eq!(type_text(&mut ui, "x"), vec![Msg::Text("#xa".into())]);
    assert_eq!(key(&mut ui, sym::RETURN, false), vec![Msg::Submit]);
    // Shift+Home chooses back to the start; typing replaces it.
    ui.input(&Input::Key {
        code: 0,
        sym: sym::HOME,
        text: None,
        pressed: true,
        repeat: false,
        composing: false,
        modifiers: Modifiers { shift: true, ..Modifiers::default() },
    });
    assert_eq!(chord(&mut ui, 'c', true).copy.as_deref(), Some("#x"));
    assert_eq!(type_text(&mut ui, "ff"), vec![Msg::Text("fa".into()), Msg::Text("ffa".into())]);
    // The program sets the text: its value wins.
    ui.layout(form("#123456"), 300.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(ui.field_text().map(|t| t.0), Some("#123456".into()));
    assert!(chord(&mut ui, 'v', true).paste);
    assert!(chord(&mut ui, 'a', true).messages.is_empty());
    assert_eq!(ui.input(&Input::Paste("red\nignored\u{7}".into())).messages, vec![Msg::Text("red".into())], "one line");
    assert_eq!(
        ui.input(&Input::Paste("a\u{7}b".into())).messages,
        vec![Msg::Text("redab".into())],
        "no control characters"
    );
    // A secret is never copied nor told.
    key(&mut ui, sym::TAB, false);
    assert_eq!(ui.field_text().map(|t| (t.1, t.2)), Some((0, 7)), "all chosen on arrival");
    assert_eq!(chord(&mut ui, 'c', true).copy, None);
    let m = ui.meaning();
    assert_eq!((m[1].value.clone(), m[1].states.clone()), (None, vec!["secret", "focused"]));
}

#[test]
fn a_secret_in_plain_sight() {
    let doc = TextDoc::new("the note");
    let options = AreaOptions { untold: true, ..doc.borrow().options().clone() };
    doc.borrow_mut().set_options(options);
    let page = column(vec![
        label("tulip-Harbor").untold().name("Password"),
        label("quiet-52").untold(),
        button(label("lamp").untold()).on_press(Msg::A).name("Show"),
        field("hunter2", Msg::Text).untold().name("New password"),
        text_area(&doc).name("Note"),
    ]);
    let mut ui = laid(page, 300.0, 300.0);
    let told = ui.meaning_text();
    for word in ["tulip", "quiet", "lamp", "hunter2", "the note"] {
        assert!(!told.contains(word), "{word} in {told}");
    }
    assert!(told.contains("label \"Password\" [secret]"), "{told}");
    // Chosen whole, and still copied neither by a key nor for a middle click.
    let f = bounds(&ui, "New password");
    let area = bounds(&ui, "Note");
    for r in [f, area] {
        click(&mut ui, r.x + 5.0, r.y + 5.0);
        let all = chord(&mut ui, 'a', true);
        assert_eq!((all.copy, all.select.filter(|t| !t.is_empty())), (None, None));
        for c in ['c', 'x'] {
            let r = chord(&mut ui, c, true);
            assert_eq!((r.copy, r.messages.len()), (None, 0));
        }
    }
    assert_eq!(doc.borrow().text(), "the note");
}

#[test]
fn a_field_undoes_and_redoes() {
    let mut ui = laid(form(""), 300.0, 100.0);
    key(&mut ui, sym::TAB, false);
    type_text(&mut ui, "hello");
    key(&mut ui, sym::BACKSPACE, false);
    key(&mut ui, sym::BACKSPACE, false);
    assert_eq!(ui.field_text().map(|t| t.0), Some("hel".into()));
    // The backspaces were one step, the typing another.
    assert_eq!(chord(&mut ui, 'z', true).messages, vec![Msg::Text("hello".into())]);
    assert_eq!(chord(&mut ui, 'z', true).messages, vec![Msg::Text(String::new())]);
    assert!(chord(&mut ui, 'z', true).messages.is_empty(), "nothing more to undo");
    assert_eq!(chord(&mut ui, 'y', true).messages, vec![Msg::Text("hello".into())]);
    let shift_z = Modifiers { ctrl: true, shift: true, ..Modifiers::default() };
    let r = ui.input(&Input::Key {
        code: 0,
        sym: 'Z' as u32,
        text: None,
        pressed: true,
        repeat: false,
        composing: false,
        modifiers: shift_z,
    });
    assert_eq!(r.messages, vec![Msg::Text("hel".into())]);
    assert_eq!(ui.field_text().map(|t| (t.1, t.2)), Some((3, 3)), "the caret comes back with the text");
    // A paste is a step of its own.
    ui.input(&Input::Paste("p".into()));
    assert_eq!(chord(&mut ui, 'z', true).messages, vec![Msg::Text("hel".into())]);
}

#[test]
fn a_field_offers_spelling_and_the_clipboard_on_a_right_click() {
    let mut ui = laid(form("teh"), 300.0, 100.0);
    let r = bounds(&ui, "Accent");
    let right = |ui: &mut Ui<Msg>, x: f32, y: f32| {
        ui.input(&Input::Button { button: MouseButton::Right, pressed: true, x, y, modifiers: Modifiers::default() })
    };
    assert!(right(&mut ui, r.x + r.w - 4.0, r.y + r.h / 2.0).used);
    let m = ui.field_menu_labels().expect("a menu");
    assert_eq!(m[0], "the");
    assert!(m.iter().any(|l| l == "Paste"));
    // Enter takes the first suggestion.
    assert_eq!(key(&mut ui, sym::RETURN, false), vec![Msg::Text("the".into())]);
    assert!(ui.field_menu_labels().is_none());
    // A secret field offers no suggestions and no copying.
    let p = bounds(&ui, "Password");
    right(&mut ui, p.x + 4.0, p.y + p.h / 2.0);
    assert_eq!(ui.field_menu_labels(), Some(vec!["Paste".to_string()]));
    // Escape closes it.
    key(&mut ui, sym::ESCAPE, false);
    assert!(ui.field_menu_labels().is_none());
}

#[test]
fn a_field_holds_so_much_and_no_more() {
    let mut ui = laid(form(""), 300.0, 100.0);
    key(&mut ui, sym::TAB, false);
    let long = "\u{e9}".repeat(3000);
    let m = ui.input(&Input::Paste(long));
    let Some(Msg::Text(t)) = m.messages.last() else { panic!("no text") };
    assert_eq!(t.len(), crate::ui::MAX_FIELD, "cut on a character's edge");
    assert!(type_text(&mut ui, "z").is_empty(), "full");
}

fn picker(sel: Option<usize>) -> Element<Msg> {
    column(vec![
        choice((0..30).map(|i| format!("item {i}")).collect(), sel, Msg::Pick).name("Fit"),
        button(label("A")).on_press(Msg::A),
    ])
}

fn is_open(ui: &Ui<Msg>) -> bool {
    ui.meaning()[0].states.contains(&"open")
}

#[test]
fn a_choice_opens_and_chooses() {
    let mut ui = laid(picker(Some(2)), 300.0, 400.0);
    let (x, y) = center(bounds(&ui, "Fit"));
    assert!(click(&mut ui, x, y).is_empty());
    assert!(is_open(&ui));
    // The list is below it: the fourth item is chosen by a click.
    let fit = bounds(&ui, "Fit");
    let item = (10.0f32 * 1.25 + 8.0).ceil();
    let at = fit.y + fit.h + 2.0 + 4.0 + 3.5 * item;
    assert_eq!(press(&mut ui, x, at, true), vec![Msg::Pick(3)]);
    press(&mut ui, x, at, false);
    assert!(!is_open(&ui));
    // Keys: Down opens, Down moves, Enter chooses; Escape closes.
    key(&mut ui, sym::TAB, false);
    key(&mut ui, sym::DOWN, false);
    assert!(is_open(&ui));
    key(&mut ui, sym::DOWN, false);
    assert_eq!(key(&mut ui, sym::RETURN, false), vec![Msg::Pick(3)]);
    key(&mut ui, sym::DOWN, false);
    key(&mut ui, sym::ESCAPE, false);
    assert!(!is_open(&ui));
    // A click elsewhere closes the list and does nothing else.
    click(&mut ui, x, y);
    assert!(is_open(&ui));
    let (ax, ay) = center(bounds(&ui, "A"));
    assert!(click(&mut ui, ax + 250.0, ay + 300.0).is_empty());
    assert!(!is_open(&ui));
}

fn long_page() -> Element<Msg> {
    scroll(
        column(
            (0..40)
                .map(|i| {
                    button(label(format!("b{i}")))
                        .on_press(if i == 39 { Msg::C } else { Msg::A })
                        .height(Length::Fixed(20.0))
                })
                .collect::<Vec<_>>(),
        )
        .width(Length::FILL),
    )
}

#[test]
fn a_named_scroll_goes_to_a_kept_place() {
    let named = || long_page().name("Page");
    let mut ui = laid(named(), 200.0, 100.0);
    assert_eq!(ui.scroll_places(), vec![("Page".to_string(), 0.0)]);
    // Asked for before a layout: taken at it, once, and kept to the content.
    ui.set_scroll_place("Page", 240.0);
    ui.layout(named(), 200.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(ui.scroll_places(), vec![("Page".to_string(), 240.0)]);
    ui.input(&Input::Scroll { x: 20.0, y: 50.0, dx: 0.0, dy: -15.0, wheel: true });
    ui.layout(named(), 200.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(ui.scroll_offset(), 180.0, "taken once, not again");
    ui.set_scroll_place("Page", 9000.0);
    ui.layout(named(), 200.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(ui.scroll_offset(), 700.0, "held at the end");
    // A scroll with no name is not told.
    assert!(laid(long_page(), 200.0, 100.0).scroll_places().is_empty());
}

#[test]
fn a_page_scrolls() {
    // 40 rows of 20: 800 tall in 100.
    let mut ui = laid(long_page(), 200.0, 100.0);
    ui.input(&Input::Scroll { x: 20.0, y: 50.0, dx: 0.0, dy: 15.0, wheel: true });
    assert_eq!(ui.scroll_offset(), vergence_look::WHEEL_NOTCH, "a notch");
    // Two fingers on a touchpad: twice their own way, whatever a notch is.
    ui.input(&Input::Scroll { x: 20.0, y: 50.0, dx: 0.0, dy: 15.0, wheel: false });
    assert_eq!(ui.scroll_offset(), vergence_look::WHEEL_NOTCH + 30.0);
    ui.input(&Input::Scroll { x: 20.0, y: 50.0, dx: 0.0, dy: 15000.0, wheel: true });
    assert_eq!(ui.scroll_offset(), 700.0, "held at the end");
    // What is under a click is what is shown there.
    assert_eq!(click(&mut ui, 20.0, 95.0), vec![Msg::C]);
    ui.input(&Input::Scroll { x: 20.0, y: 50.0, dx: 0.0, dy: -15000.0, wheel: true });
    // Tab back from nothing reaches the last, and brings it into view.
    key(&mut ui, sym::TAB, true);
    assert!(ui.scroll_offset() >= 700.0, "{}", ui.scroll_offset());
    assert_eq!(key(&mut ui, sym::RETURN, false), vec![Msg::C]);
    key(&mut ui, sym::HOME, false);
    assert_eq!(ui.scroll_offset(), 0.0);
    // Laid out again: the place is kept.
    key(&mut ui, sym::PAGE_DOWN, false);
    let kept = ui.scroll_offset();
    assert!(kept > 0.0);
    ui.layout(long_page(), 200.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(ui.scroll_offset(), kept);
    // The scrollbar's thumb is dragged to the bottom.
    let at_bar = 200.0 - 2.0 - 3.0;
    press(&mut ui, at_bar, 10.0, true);
    ui.input(&Input::PointerMoved { x: at_bar, y: 500.0 });
    press(&mut ui, at_bar, 500.0, false);
    assert_eq!(ui.scroll_offset(), 700.0);
}

/// With no focus in it, a page takes Page Up and Down but not Home and End:
/// those stay the program's (a viewer's first and last picture).
#[test]
fn home_and_end_go_to_a_page_only_with_the_focus_in_it() {
    let mut ui = laid(long_page(), 200.0, 100.0);
    key(&mut ui, sym::END, false);
    assert_eq!(ui.scroll_offset(), 0.0, "End left to the program");
    key(&mut ui, sym::PAGE_DOWN, false);
    let paged = ui.scroll_offset();
    assert!(paged > 0.0, "Page Down still moves it");
    key(&mut ui, sym::HOME, false);
    assert_eq!(ui.scroll_offset(), paged, "Home left to the program");
    // The focus in it: Home and End move it.
    key(&mut ui, sym::TAB, false);
    key(&mut ui, sym::END, false);
    assert_eq!(ui.scroll_offset(), 700.0);
}

/// Under the window's bar (Settings, a window whose content runs up under the
/// frosted bar), a scroll bar starts below it: its thumb, at the top, is
/// never drawn under the bar (Dave, 2026-11-14; fixed in 1d408bc, guarded here).
#[test]
fn a_scroll_bar_starts_below_the_window_s_bar() {
    let mut ui = laid(long_page(), 200.0, 300.0);
    let top = ui.thumbs().first().copied().expect("a long page has a bar");
    assert!(top.y < 30.0, "with no bar over the window, from its top ({})", top.y);
    ui.set_under_bar(30.0);
    let below = ui.thumbs().first().copied().expect("still a bar");
    assert!(below.y >= 30.0, "the thumb starts below the bar ({} < 30)", below.y);
    assert!(below.y + below.h <= 300.0, "and ends inside the window");
    // Scrolled to the end, the thumb sits at the track's foot as before.
    let at_bar = 200.0 - 2.0 - 3.0;
    press(&mut ui, at_bar, 40.0, true);
    ui.input(&Input::PointerMoved { x: at_bar, y: 900.0 });
    press(&mut ui, at_bar, 900.0, false);
    let end = ui.thumbs().first().copied().unwrap();
    assert!(end.y >= 30.0 && end.y + end.h <= 300.5, "at the end, inside the track ({end:?})");
}

/// A named scroll tells its size: all it holds, what shows, and the room
/// its content has across, less the bar's gutter once the bar shows.
#[test]
fn a_scroll_tells_its_size_and_the_room_its_content_has() {
    let ui = laid(long_page().name("Page"), 200.0, 100.0);
    let (name, s) = ui.scroll_spans().into_iter().next().expect("a named scroll");
    assert_eq!(name, "Page");
    assert_eq!((s.content, s.view), (800.0, 100.0));
    assert_eq!(s.across, 190.0, "200 less the gutter: the bar shows");
    // All of it showing: no bar, no gutter.
    let ui = laid(long_page().name("Page"), 200.0, 900.0);
    assert_eq!(ui.scroll_spans()[0].1.across, 200.0);
}

/// A scroll bar widens once the pointer stays near it, not for one passing
/// over it, and narrows when the pointer leaves the window.
#[test]
fn a_scroll_bar_widens_for_a_pointer_that_stays() {
    let mut ui = laid(long_page(), 200.0, 100.0);
    let at_bar = 200.0 - 2.0 - 3.0;
    let r = ui.input(&Input::PointerMoved { x: at_bar, y: 50.0 });
    assert!(!ui.bar_wide(), "not at once");
    assert!(r.recheck.is_some(), "a look again asked for");
    // Passing on: never widened.
    ui.input(&Input::PointerMoved { x: 20.0, y: 50.0 });
    assert!(!ui.bar_wide());
    // Staying: wide after the settle time.
    ui.input(&Input::PointerMoved { x: at_bar, y: 50.0 });
    std::thread::sleep(std::time::Duration::from_millis(130));
    ui.input(&Input::PointerMoved { x: at_bar, y: 51.0 });
    assert!(ui.bar_wide(), "the pointer stayed");
    // Leaving the window over it: narrow again.
    ui.input(&Input::PointerLeft);
    assert!(!ui.bar_wide(), "the pointer left");
}

#[test]
fn a_finger_scrolls_and_flicks() {
    let mut ui = laid(long_page(), 200.0, 100.0);
    let t = |phase, y| Input::Touch { id: 3, phase, x: 20.0, y };
    // Down on a button, then dragged up: the page moves and the button is not pressed.
    ui.input(&t(Phase::Down, 90.0));
    ui.input(&t(Phase::Moved, 80.0));
    ui.input(&t(Phase::Moved, 60.0));
    assert_eq!(ui.scroll_offset(), 30.0, "from where it passed the slop");
    std::thread::sleep(std::time::Duration::from_millis(10));
    ui.input(&t(Phase::Moved, 40.0));
    assert!(ui.input(&t(Phase::Up, 40.0)).messages.is_empty());
    assert!(ui.animating(), "it goes on by itself");
    let before = ui.scroll_offset();
    let now = std::time::Instant::now();
    ui.advance(now);
    ui.advance(now + std::time::Duration::from_millis(50));
    assert!(ui.scroll_offset() > before);
    for k in 1..200 {
        ui.advance(now + std::time::Duration::from_millis(50 + 16 * k));
    }
    assert!(!ui.animating(), "and stops");
    // A tap that does not move presses.
    ui.input(&Input::Scroll { x: 20.0, y: 50.0, dx: 0.0, dy: -15000.0, wheel: true });
    ui.input(&t(Phase::Down, 5.0));
    assert_eq!(ui.input(&t(Phase::Up, 5.0)).messages, vec![Msg::A]);
}

#[test]
fn a_drawing_hears_in_its_own_coordinates() {
    let page = column(vec![
        space().height(Length::Fixed(30.0)),
        drawing(|_, _, _, _| {}).on_touch(|t| Some(Msg::Touched(t))).name("Screens"),
    ])
    .width(Length::FILL);
    let mut ui = laid(page, 300.0, 200.0);
    let r = bounds(&ui, "Screens");
    assert_eq!((r.y, r.h), (30.0, 100.0));
    assert_eq!(press(&mut ui, 10.0, 40.0, true), vec![Msg::Touched(Touch::Press { x: 10.0, y: 10.0 })]);
    // Held: it hears the pointer even outside.
    assert_eq!(
        ui.input(&Input::PointerMoved { x: 50.0, y: 0.0 }).messages,
        vec![Msg::Touched(Touch::Move { x: 50.0, y: -30.0, pressed: true })]
    );
    assert_eq!(press(&mut ui, 50.0, 0.0, false), vec![Msg::Touched(Touch::Release { x: 50.0, y: -30.0 })]);
    ui.input(&Input::PointerMoved { x: 20.0, y: 50.0 });
    assert_eq!(ui.input(&Input::PointerLeft).messages, vec![Msg::Touched(Touch::Leave)]);
}

#[test]
fn a_picture_is_drawn_to_fit() {
    use std::sync::Arc;
    use vergence_render::Cpu;
    use vergence_scene::Image;
    use vergence_text::db::FontDb;
    // Two pixels, red then blue; contained in 40 x 40 it is 40 x 20, in the middle.
    let image = Arc::new(Image { width: 2, height: 1, rgba: vec![255, 0, 0, 255, 0, 0, 255, 255] });
    let mut ui =
        laid(column(vec![picture::<Msg>(image).width(Length::Fixed(40.0)).height(Length::Fixed(40.0))]), 40.0, 40.0);
    let mut scene = Scene::new(40.0, 40.0);
    let mut fonts = Fonts::new(FontDb::default());
    ui.draw(&mut scene, &mut fonts, &Theme::default());
    let p = Cpu::new().render(&scene, &mut fonts, 1.0, vergence_scene::Color::rgb(0, 0, 0)).expect("renders");
    assert!(p.pixel(2, 20)[0] > 200, "red on the left: {:?}", p.pixel(2, 20));
    assert!(p.pixel(37, 20)[2] > 200, "blue on the right: {:?}", p.pixel(37, 20));
    assert_eq!(p.pixel(20, 5), [0, 0, 0, 255], "nothing above it");
}

fn fuzz_page() -> Element<Msg> {
    scroll(
        column(vec![
            label("Title").size(20.0),
            row(vec![
                button(label("A")).on_press(Msg::A),
                switch(true, Msg::Toggle),
                slider(0.0, 1.0, 0.5, Msg::Value).on_release(Msg::Done),
            ]),
            field("text", Msg::Text).on_submit(Msg::Submit),
            choice(vec!["one".into(), "two".into()], Some(0), Msg::Pick),
            drawing(|s, _, r, t| {
                s.fill(r, t.card);
            })
            .on_touch(|t| Some(Msg::Touched(t))),
            scroll(column((0..20).map(|i| label(format!("line {i}"))).collect()).width(Length::FILL))
                .height(Length::Fixed(60.0)),
            button(label("C")).on_press(Msg::C),
        ])
        .spacing(6.0)
        .width(Length::FILL),
    )
}

#[test]
fn every_widget_drawn_without_fault() {
    use vergence_render::Cpu;
    use vergence_text::db::FontDb;
    let mut ui = laid(fuzz_page(), 400.0, 300.0);
    key(&mut ui, sym::TAB, false);
    key(&mut ui, sym::TAB, false);
    let mut fonts = Fonts::new(FontDb::default());
    for theme in [Theme::default(), Theme::new(false, vergence_scene::Color::rgb(200, 0, 0), true)] {
        let mut scene = Scene::new(400.0, 300.0);
        ui.draw(&mut scene, &mut fonts, &theme);
        scene.validate().expect("a valid scene");
        Cpu::new().render(&scene, &mut fonts, 1.5, theme.page).expect("renders");
    }
}

/// Random input of every kind on a page of every widget: nothing panics,
/// what is remembered stays in bounds, every scene is valid.
/// `FUZZ_ITERS` for a long run.
#[test]
fn fuzz_input_on_every_widget() {
    use vergence_text::db::FontDb;
    let rounds: u64 = std::env::var("FUZZ_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut fonts = Fonts::new(FontDb::default());
    let mut ui = laid(fuzz_page(), 400.0, 300.0);
    let keys = [
        sym::TAB,
        sym::RETURN,
        ' ' as u32,
        sym::LEFT,
        sym::RIGHT,
        sym::UP,
        sym::DOWN,
        sym::HOME,
        sym::END,
        sym::PAGE_UP,
        sym::PAGE_DOWN,
        sym::BACKSPACE,
        sym::DELETE,
        sym::ESCAPE,
        'a' as u32,
        'c' as u32,
        'v' as u32,
        'x' as u32,
    ];
    let pastes = ["", "pasted", "two\nlines", "\u{1b}[31m", "e\u{301}\u{e9}"];
    for round in 0..rounds {
        let x = (next() % 500) as f32 - 50.0;
        let y = (next() % 400) as f32 - 50.0;
        let m =
            Modifiers { shift: next() % 4 == 0, ctrl: next() % 6 == 0, alt: next() % 10 == 0, ..Modifiers::default() };
        let input = match next() % 10 {
            0 => Input::PointerMoved { x, y },
            1 | 2 => Input::Button { button: MouseButton::Left, pressed: next() % 2 == 0, x, y, modifiers: m },
            3 => Input::Scroll { x, y, dx: 0.0, dy: (next() % 200) as f32 - 100.0, wheel: true },
            4 => Input::Touch {
                id: (next() % 3) as i32,
                phase: [Phase::Down, Phase::Moved, Phase::Up, Phase::Cancelled][(next() % 4) as usize],
                x,
                y,
            },
            5 | 6 => {
                let k = keys[(next() % keys.len() as u64) as usize];
                Input::Key {
                    code: 0,
                    sym: k,
                    text: char::from_u32(k).filter(|c| !c.is_control() && k < 0x100).map(|c| c.to_string()),
                    pressed: next() % 3 != 0,
                    repeat: next() % 5 == 0,
                    composing: false,
                    modifiers: m,
                }
            }
            7 => Input::Paste(pastes[(next() % pastes.len() as u64) as usize].into()),
            8 => Input::PointerLeft,
            _ => Input::Focus(next() % 2 == 0),
        };
        let r = ui.input(&input);
        // The program does as it was told, now and then building the tree again.
        if !r.messages.is_empty() && round % 3 == 0 {
            ui.layout(fuzz_page(), 400.0, 300.0, &mut Fixed, 10.0);
        }
        if round % 97 == 0 {
            ui.advance(std::time::Instant::now());
            let _ = ui.meaning();
            let mut scene = Scene::new(400.0, 300.0);
            ui.draw(&mut scene, &mut fonts, &Theme::default());
            scene.validate().expect("a valid scene");
        }
        if let Some((t, a, c)) = ui.field_text() {
            assert!(a <= t.len() && c <= t.len() && t.is_char_boundary(a) && t.is_char_boundary(c));
        }
    }
}

#[test]
fn a_wrapping_row_makes_lines() {
    // Tiles 40 wide with gaps of 10 in 100: two to a line, three lines.
    let tiles = (0..5).map(|i| label(format!("t{i}")).width(Length::Fixed(40.0)).height(Length::Fixed(20.0))).collect();
    let ui = laid(
        column(vec![row(tiles).spacing(10.0).wrap().width(Length::FILL), label("after")]).width(Length::FILL),
        100.0,
        300.0,
    );
    assert_eq!(bounds(&ui, "t0"), Rect::new(0.0, 0.0, 40.0, 20.0));
    assert_eq!(bounds(&ui, "t1"), Rect::new(50.0, 0.0, 40.0, 20.0));
    assert_eq!(bounds(&ui, "t2"), Rect::new(0.0, 30.0, 40.0, 20.0));
    assert_eq!(bounds(&ui, "t4"), Rect::new(0.0, 60.0, 40.0, 20.0));
    assert_eq!(bounds(&ui, "after").y, 80.0, "the row is as tall as its lines");
}

/// A text area drawn through the CPU renderer with the machine's fonts:
/// the line numbers in their gutter, a wrapped line, the selection.
/// `VERGENCE_SHOT=file.ppm` keeps the picture to look at.
#[test]
fn a_text_area_is_drawn() {
    use vergence_render::Cpu;
    // Monospace at 13, as the geometry below expects (the desktop's is 16 by default).
    let theme = Theme { mono_size: 13.0, ..Theme::default() };
    let mut fonts = Fonts::system();
    let text: String = (1..=40)
        .map(|i| {
            if i == 3 {
                "\tA long line that has to wrap at the edge of the area, more than once, because it goes on and on.\n"
                    .to_string()
            } else {
                format!("line {i}\n")
            }
        })
        .collect();
    let doc = crate::TextDoc::new(&text);
    let mut ui = laid(
        column(vec![crate::text_area(&doc).on_change(Msg::A)]).width(Length::FILL).height(Length::FILL),
        360.0,
        240.0,
    );
    // Drawn once to measure, then a triple click chooses the second line.
    let mut scene = Scene::new(360.0, 240.0);
    ui.draw(&mut scene, &mut fonts, &theme);
    let y = 4.0 + 20.0;
    for _ in 0..3 {
        press(&mut ui, 100.0, y, true);
        press(&mut ui, 100.0, y, false);
    }
    assert_eq!(doc.borrow().selected_text(), "line 2\n");
    let mut scene = Scene::new(360.0, 240.0);
    ui.draw(&mut scene, &mut fonts, &theme);
    let p = Cpu::new().render(&scene, &mut fonts, 2.0, theme.page).expect("renders");
    if let Some(path) = std::env::var_os("VERGENCE_SHOT") {
        let mut out = format!("P6 {} {} 255\n", p.width, p.height).into_bytes();
        for px in p.data.chunks_exact(4) {
            out.extend_from_slice(&px[..3]);
        }
        std::fs::write(path, out).expect("writes the picture");
    }
    assert!(doc.borrow().selection().0 != doc.borrow().selection().1, "a line is chosen");
    let m = ui.meaning();
    assert!(m.iter().any(|m| m.role == "text area" && m.states.contains(&"focused")));
}

/// An icon as the toolbar's are: a drawing in a button.
fn icon_like() -> Element<Msg> {
    drawing(|_, _, _, _| {}).width(Length::Fixed(16.0)).height(Length::Fixed(16.0))
}

/// The meaning node id of the widget named `name`.
fn id_of(ui: &Ui<Msg>, name: &str) -> u64 {
    ui.meaning()
        .into_iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("no {name:?} in\n{}", ui.meaning_text()))
        .id
}

fn act(ui: &mut Ui<Msg>, name: &str, action: vergence_ui::Action) -> Result<Vec<Msg>, String> {
    let id = id_of(ui, name);
    ui.act(id, &action).map(|r| r.messages)
}

#[test]
fn actions_by_meaning_do_what_input_does() {
    use vergence_ui::Action;
    let page = || {
        column(vec![
            button(label("Save")).on_press(Msg::A).name("Save"),
            button(label("Later")).name("Later"),
            switch(false, Msg::Toggle).name("Repeat"),
            slider(0.0, 100.0, 50.0, Msg::Value).on_release(Msg::Done).name("Delay"),
            field("Ann", Msg::Text).name("Name"),
            field("12", Msg::Text).on_submit(Msg::Done).name("Page"),
            button(icon_like()).on_press(Msg::A).name("Back"),
            drawing(|_, _, _, _| {}).name("Pages").value("Page 3 of 10"),
            field("hunter2", Msg::Text).secret().name("Password"),
            choice(vec!["Inter".into(), "JetBrains Mono".into()], Some(0), Msg::Pick).name("Font"),
            label("Hello"),
        ])
    };
    let mut ui = laid(page(), 300.0, 400.0);
    assert_eq!(act(&mut ui, "Save", Action::Press), Ok(vec![Msg::A]));
    assert_eq!(act(&mut ui, "Later", Action::Press), Err("it is off".into()), "a button with nothing to do");
    assert_eq!(act(&mut ui, "Repeat", Action::Press), Ok(vec![Msg::Toggle(true)]));
    assert_eq!(act(&mut ui, "Repeat", Action::Set("on".into())), Ok(vec![Msg::Toggle(true)]));
    assert_eq!(act(&mut ui, "Repeat", Action::Set("off".into())), Ok(vec![]), "already off");
    assert_eq!(
        act(&mut ui, "Delay", Action::Set("250".into())),
        Ok(vec![Msg::Value(100.0), Msg::Done]),
        "kept within its range"
    );
    assert!(act(&mut ui, "Delay", Action::Set("loud".into())).is_err());
    // A field's whole text replaced, as typing over it would.
    assert_eq!(act(&mut ui, "Name", Action::Set("Dave".into())), Ok(vec![Msg::Text("Dave".into())]));
    assert_eq!(act(&mut ui, "Password", Action::Set("x".into())), Err("a secret field is not set by actions".into()));
    assert_eq!(
        act(&mut ui, "Font", Action::Choose("jetbrains mono".into())),
        Ok(vec![Msg::Pick(1)]),
        "by name, any case"
    );
    assert_eq!(act(&mut ui, "Font", Action::Set("Inter".into())), Ok(vec![Msg::Pick(0)]), "set means choose");
    assert_eq!(
        act(&mut ui, "Font", Action::Choose("Comic Sans".into())),
        Err("no item named \"Comic Sans\" (its items: Inter, JetBrains Mono)".into()),
        "says what there is"
    );
    assert_eq!(act(&mut ui, "Hello", Action::Press), Err("it cannot be pressed".into()));
    // A field pressed: Enter in it; one with nothing to do with Enter says so.
    assert_eq!(act(&mut ui, "Page", Action::Press), Ok(vec![Msg::Done]));
    assert_eq!(act(&mut ui, "Name", Action::Press), Err("it does nothing with Enter".into()));
    // A drawing tells what it shows; an icon in a button is the button's.
    assert!(
        ui.meaning()
            .iter()
            .any(|m| m.role == "drawing" && m.name == "Pages" && m.value.as_deref() == Some("Page 3 of 10"))
    );
    assert!(
        !ui.meaning().iter().any(|m| m.role == "drawing" && m.name.is_empty()),
        "no nameless icons:\n{}",
        ui.meaning_text()
    );
    assert_eq!(ui.act(9_999_999, &Action::Press).err(), Some("no such node".into()));
    // No action moves the focus but Focus.
    assert_eq!(ui.focused(), None);
    assert!(act(&mut ui, "Name", Action::Focus).is_ok());
    assert_eq!(ui.focused(), Some(id_of(&ui, "Name")));
    assert!(ui.meaning().iter().any(|m| m.name == "Name" && m.states.contains(&"focused")));
    assert_eq!(act(&mut ui, "Hello", Action::Focus), Err("it cannot take the keyboard".into()));
}

#[test]
fn reveal_scrolls_a_widget_into_view() {
    use vergence_ui::Action;
    let rows: Vec<Element<Msg>> =
        (0..40).map(|i| button(label(format!("Row {i}"))).on_press(Msg::A).name(format!("Row {i}"))).collect();
    let mut ui = laid(scroll(column(rows)).name("List"), 200.0, 100.0);
    let before = bounds(&ui, "Row 30");
    assert!(before.y > 100.0, "out of sight first: {before:?}");
    assert!(act(&mut ui, "Row 30", Action::Reveal).is_ok());
    let after = bounds(&ui, "Row 30");
    assert!(after.y >= 0.0 && after.y + after.h <= 100.0, "in sight after: {after:?}");
    // A press reveals what it presses too.
    let mut ui = laid(
        scroll(column(
            (0..40).map(|i| button(label(format!("Row {i}"))).on_press(Msg::B).name(format!("Row {i}"))).collect(),
        )),
        200.0,
        100.0,
    );
    assert_eq!(act(&mut ui, "Row 39", Action::Press), Ok(vec![Msg::B]));
    let at = bounds(&ui, "Row 39");
    assert!(at.y + at.h <= 100.0, "{at:?}");
}

#[test]
fn a_text_area_set_by_action_is_one_step_to_undo() {
    use vergence_ui::Action;
    let doc = crate::textarea::TextDoc::new("first line\nsecond");
    let mut ui = laid(column(vec![crate::textarea::text_area::<Msg>(&doc).name("Notes")]), 300.0, 200.0);
    assert!(act(&mut ui, "Notes", Action::Set("all new\ntext".into())).is_ok());
    assert_eq!(doc.borrow().text(), "all new\ntext");
    assert!(doc.borrow_mut().undo());
    assert_eq!(doc.borrow().text(), "first line\nsecond", "one undo brings it back");
    // A read-only one refuses.
    let ro = crate::textarea::TextDoc::with_options(
        "x",
        crate::textarea::AreaOptions { editable: false, ..Default::default() },
    );
    let mut ui = laid(column(vec![crate::textarea::text_area::<Msg>(&ro).name("Log")]), 300.0, 200.0);
    assert_eq!(act(&mut ui, "Log", Action::Set("y".into())), Err("it is off".into()));
}

/// A wall of 10,000 cells in a scrolling place, 4 columns of 100 x 120
/// with gaps of 10, in a place 400 x 600.
fn wall(count: usize) -> Element<Msg> {
    scroll(grid(
        count,
        |w| {
            let cols = ((w + 10.0) / 110.0).floor().max(1.0) as usize;
            (cols, (w - 10.0 * (cols - 1) as f32) / cols as f32, 120.0)
        },
        10.0,
        10.0,
        |i, _| label(format!("cell {i}")),
    ))
}

fn built(ui: &Ui<Msg>) -> Vec<usize> {
    let mut v: Vec<usize> =
        ui.meaning().into_iter().filter_map(|m| m.name.strip_prefix("cell ")?.parse().ok()).collect();
    v.sort();
    v
}

#[test]
fn a_grid_builds_only_the_rows_in_view_and_its_height_is_true() {
    let mut ui = laid(wall(10_000), 450.0, 600.0);
    let cells = built(&ui);
    // What shows (600 high: 5 rows) and a screen below: about 10 rows of 4.
    assert!(!cells.is_empty() && cells.len() <= 4 * 12, "{} built", cells.len());
    assert_eq!(cells[0], 0);
    // The scroll's content is all 2,500 rows tall, built or not.
    assert_eq!(ui.overflow(), Some(2500.0 * 120.0 + 2499.0 * 10.0 - 600.0));
    // Scrolled far: a relayout is asked for, and the rows there are built.
    assert!(!ui.take_relayout());
    ui.input(&Input::Scroll { x: 20.0, y: 50.0, dx: 0.0, dy: 130.0 * 1000.0 / 15.0, wheel: true });
    assert!(ui.take_relayout());
    ui.layout(wall(10_000), 450.0, 600.0, &mut Fixed, 10.0);
    let row = (ui.scroll_offset() / 130.0) as usize;
    assert!(row > 20, "scrolled to row {row}");
    let cells = built(&ui);
    assert!(cells.contains(&(row * 4)), "row {row}: {:?}", &cells[..cells.len().min(8)]);
    assert!(!cells.contains(&0));
    assert!(cells.len() <= 4 * 16);
    // A small scroll within what was built asks for nothing.
    ui.input(&Input::Scroll { x: 20.0, y: 50.0, dx: 0.0, dy: 15.0, wheel: true });
    assert!(!ui.take_relayout());
}

#[test]
fn a_grid_sent_to_a_place_builds_the_rows_there_at_once() {
    let named = |count| wall(count).name("wall");
    let mut ui = laid(named(10_000), 450.0, 600.0);
    ui.set_scroll_place("wall", 130.0 * 500.0);
    ui.layout(named(10_000), 450.0, 600.0, &mut Fixed, 10.0);
    assert!(built(&ui).contains(&2000), "the rows where it was sent, in the same layout");
    // Past the end, and then the content far shorter than where it was: the last rows.
    ui.set_scroll_place("wall", 9.0e6);
    ui.layout(named(10_000), 450.0, 600.0, &mut Fixed, 10.0);
    assert!(built(&ui).contains(&9_999));
    ui.layout(named(100), 450.0, 600.0, &mut Fixed, 10.0);
    assert!(built(&ui).contains(&99));
}

#[test]
fn an_element_after_a_row_moves_the_rows_below_down() {
    let make = |after: bool| {
        let g = grid(8, |_| (4, 100.0, 120.0), 10.0, 10.0, |i, _| label(format!("cell {i}")));
        // After item 2: the first row (4 to a row).
        let g = if after { g.after_item(2, 300.0, label("panel")) } else { g };
        column(vec![g])
    };
    let plain = laid(make(false), 450.0, 2000.0);
    let opened = laid(make(true), 450.0, 2000.0);
    assert_eq!(bounds(&plain, "cell 4").y, 130.0);
    assert_eq!(bounds(&opened, "cell 3").y, 0.0);
    assert_eq!(bounds(&opened, "panel").y, 130.0);
    assert_eq!(bounds(&opened, "cell 4").y, 130.0 + 310.0);
}

#[test]
fn a_window_without_the_keyboard_keeps_its_caret_steady() {
    let mut ui = laid(field("hello", Msg::Text).autofocus(), 300.0, 100.0);
    assert!(ui.focused().is_some(), "the field has the focus");
    assert!(ui.next_timer().is_some(), "its caret blinks");
    ui.input(&Input::Focus(false));
    assert!(!ui.has_keyboard());
    assert_eq!(ui.next_timer(), None, "nothing blinks in the background, nothing wakes it");
    assert!(ui.focused().is_some(), "the field keeps the focus inside the window");
    ui.input(&Input::Focus(true));
    assert!(ui.has_keyboard());
    assert!(ui.next_timer().is_some(), "blinking again, from now");
}

#[test]
fn a_program_puts_the_keyboard_in_a_named_field_and_takes_it_out() {
    let page = || {
        column(vec![button(label("Go")).on_press(Msg::Text(String::new())), field("Bach", Msg::Text).name("search")])
    };
    let mut ui = laid(page(), 300.0, 100.0);
    assert_eq!(ui.focused_name(), None);
    ui.set_focus_place(Some("search"));
    ui.layout(page(), 300.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(ui.focused_name().as_deref(), Some("search"));
    // Its text chosen: typing replaces it.
    ui.input(&Input::Key {
        sym: 'x' as u32,
        code: 0,
        text: Some("x".into()),
        pressed: true,
        repeat: false,
        composing: false,
        modifiers: Default::default(),
    });
    assert_eq!(ui.field_text().map(|(t, _, _)| t).as_deref(), Some("x"));
    ui.set_focus_place(None);
    ui.layout(page(), 300.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(ui.focused_name(), None);
}

#[test]
fn a_field_whose_text_grows_when_it_takes_the_keyboard_keeps_it_all_chosen() {
    // Shown short until it has the keyboard, whole then (Navigate's address).
    let page = |text: &str| column(vec![field(text.to_string(), Msg::Text).name("address")]);
    let mut ui = laid(page("example.org"), 300.0, 100.0);
    ui.set_focus_place(Some("address"));
    ui.layout(page("example.org"), 300.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(ui.field_text(), Some(("example.org".into(), 0, 11)));
    let whole = "https://example.org/a/long/path?q=1";
    ui.layout(page(whole), 300.0, 100.0, &mut Fixed, 10.0);
    assert_eq!(ui.field_text(), Some((whole.into(), 0, whole.len())), "the whole address chosen");
    // A caret alone stays where it was (at most the text's end).
    ui.input(&Input::Key {
        sym: 0xff50,
        code: 0,
        text: None,
        pressed: true,
        repeat: false,
        composing: false,
        modifiers: Default::default(),
    });
    let (_, a, c) = ui.field_text().unwrap();
    assert_eq!(a, c, "Home: nothing chosen");
    ui.layout(page("https://example.org/"), 300.0, 100.0, &mut Fixed, 10.0);
    let (_, a, c) = ui.field_text().unwrap();
    assert_eq!(a, c, "new text with nothing chosen chooses nothing");
}

#[test]
fn an_element_fades_and_blurs_with_everything_in_it() {
    use vergence_render::Cpu;
    use vergence_scene::Command;
    use vergence_text::db::FontDb;
    // A faded, blurred panel holding a clipping panel holding a white fill:
    // the blur opens before the inner clip and closes after it, the fill is
    // half as opaque, and the scene is whole.
    let inner = panel(drawing::<Msg>(|scene, _, r, _| {
        scene.fill(r, vergence_scene::Color::rgb(255, 255, 255));
    }))
    .clip()
    .width(Length::Fixed(20.0))
    .height(Length::Fixed(20.0));
    let outer = panel(inner).padding(10.0).opacity(0.5).blur(3.0);
    let mut ui = laid(column(vec![outer, space().height(Length::Fixed(10.0))]), 60.0, 60.0);
    let mut scene = Scene::new(60.0, 60.0);
    let mut fonts = Fonts::new(FontDb::default());
    ui.draw(&mut scene, &mut fonts, &Theme::default());
    assert!(scene.validate().is_ok(), "{:?}", scene.validate());
    let kinds: Vec<&str> = scene
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::PushBlur { .. } => Some("blur"),
            Command::PopBlur => Some("/blur"),
            Command::PushClip { .. } => Some("clip"),
            Command::PopClip => Some("/clip"),
            _ => None,
        })
        .collect();
    let b = kinds.iter().position(|k| *k == "blur").expect("a blur");
    let c = kinds.iter().position(|k| *k == "clip").expect("a clip");
    assert!(b < c && kinds.iter().position(|k| *k == "/clip") < kinds.iter().position(|k| *k == "/blur"), "{kinds:?}");
    let white = scene.commands.iter().find_map(|c| match c {
        Command::Fill { color, .. } if color.r == 255 && color.g == 255 => Some(color.a),
        _ => None,
    });
    assert_eq!(white, Some(128), "faded by half");
    // Drawn: soft at the fill's edge, not a sharp step.
    let p = Cpu::new().render(&scene, &mut fonts, 1.0, vergence_scene::Color::rgb(0, 0, 0)).expect("renders");
    let (mid, edge, out) = (p.pixel(20, 20)[0], p.pixel(10, 20)[0], p.pixel(5, 20)[0]);
    assert!(mid > 90 && edge > 20 && edge < mid && out < edge, "{mid} {edge} {out}");
}

/// Selecting with the mouse makes the primary selection (a double click on
/// a word, here); a secret field's text never does; a middle click on an
/// editable field asks for the primary selection to paste there.
#[test]
fn a_selection_is_the_primary_selection_and_a_middle_click_pastes_it() {
    let mut ui = laid(
        column(vec![
            field("hello world", Msg::Text).name("Words"),
            field("hunter2", Msg::Text).secret().name("Password"),
        ]),
        300.0,
        100.0,
    );
    let middle = |ui: &mut Ui<Msg>, x: f32, y: f32| {
        ui.input(&Input::Button { button: MouseButton::Middle, pressed: true, x, y, modifiers: Modifiers::default() })
    };
    let words = bounds(&ui, "Words");
    let (x, y) = (words.x + 6.0, words.y + words.h / 2.0);
    press(&mut ui, x, y, true);
    press(&mut ui, x, y, false);
    press(&mut ui, x, y, true);
    let r =
        ui.input(&Input::Button { button: MouseButton::Left, pressed: false, x, y, modifiers: Modifiers::default() });
    // A whole word of the field (which one depends on where its text sits).
    assert!(matches!(r.select.as_deref(), Some("hello" | "world")), "{:?}", r.select);
    let secret = bounds(&ui, "Password");
    let (sx, sy) = (secret.x + 6.0, secret.y + secret.h / 2.0);
    press(&mut ui, sx, sy, true);
    press(&mut ui, sx, sy, false);
    press(&mut ui, sx, sy, true);
    let r = ui.input(&Input::Button {
        button: MouseButton::Left,
        pressed: false,
        x: sx,
        y: sy,
        modifiers: Modifiers::default(),
    });
    assert_eq!(r.select, None);
    assert!(middle(&mut ui, x, y).paste_primary);
}

#[test]
fn a_page_that_takes_the_keyboard_takes_it_from_the_window_s_field() {
    let view = crate::web::WebView::default();
    let root =
        || column(vec![field("example.org", Msg::Text).name("Address").autofocus(), crate::element::web_view(&view)]);
    let mut ui = Ui::new();
    ui.set_server_menus(true);
    ui.layout(root(), 300.0, 200.0, &mut Fixed, 10.0);
    let _ = ui.embeds();
    assert_eq!(ui.focused_name().as_deref(), Some("Address"));
    // Something else the page says leaves the field as it is.
    view.heard(vergence_protocol::web::WebEvent::Title { view: 1, title: "Example".into() });
    ui.web_woken();
    assert_eq!(ui.focused_name().as_deref(), Some("Address"));
    // A click in the page: the field lets go (not kept steady and gray, as
    // for another window).
    view.heard(vergence_protocol::web::WebEvent::KeysIn { view: 1 });
    assert!(ui.web_woken());
    assert_eq!(ui.focused(), None);
    assert_eq!(ui.focused_name(), None);
}

/// A strip of `n` thumbnails 60 x 40 side by side in a sideways scrolling
/// place, over a label; the one at `mark` kept in view.
fn strip(n: usize, mark: Option<usize>) -> Element<Msg> {
    let thumbs = (0..n)
        .map(|i| {
            let b = button(label(format!("t{i}")))
                .on_press(Msg::Pick(i))
                .name(format!("t{i}"))
                .key(i as u64)
                .width(Length::Fixed(60.0))
                .height(Length::Fixed(40.0));
            if mark == Some(i) { b.keep_in_view() } else { b }
        })
        .collect();
    column(vec![scroll(row(thumbs)).across().name("Strip"), label("Below").name("Below")])
}

#[test]
fn a_sideways_place_lays_its_child_out_wide() {
    // 20 thumbnails of 60: 1200 wide in 300.
    let ui = laid(strip(20, None), 300.0, 200.0);
    let s = bounds(&ui, "Strip");
    assert_eq!((s.w, s.h), (300.0, 40.0 + crate::layout::SCROLL_GUTTER), "as tall as its child and the gutter");
    assert_eq!(bounds(&ui, "t0").x, 0.0);
    assert_eq!(bounds(&ui, "t10").x, 600.0, "laid out past the place's edge");
    assert!(bounds(&ui, "Below").y >= s.h, "what follows sits under it");
    // Three fit: no gutter, nothing to scroll.
    let ui = laid(strip(3, None), 300.0, 200.0);
    assert_eq!(bounds(&ui, "Strip").h, 40.0);
}

#[test]
fn a_wheel_moves_a_sideways_place_sideways() {
    let mut ui = laid(strip(20, None), 300.0, 200.0);
    // A plain wheel's turn: it has no other way to go.
    ui.input(&Input::Scroll { x: 20.0, y: 20.0, dx: 0.0, dy: 15.0, wheel: true });
    assert_eq!(ui.scroll_offset(), 60.0);
    let t0 = bounds(&ui, "t0");
    assert_eq!((t0.x, t0.y), (-60.0, 0.0), "moved left, not up");
    // A touchpad's sideways swipe.
    ui.input(&Input::Scroll { x: 20.0, y: 20.0, dx: 10.0, dy: 0.0, wheel: false });
    assert_eq!(ui.scroll_offset(), 80.0);
    ui.input(&Input::Scroll { x: 20.0, y: 20.0, dx: 0.0, dy: 15000.0, wheel: true });
    assert_eq!(ui.scroll_offset(), 900.0, "held at the end");
    // What is under a click is what is shown there.
    assert_eq!(click(&mut ui, 290.0, 20.0), vec![Msg::Pick(19)]);
}

#[test]
fn a_sideways_place_s_bar_runs_along_its_foot() {
    let mut ui = laid(strip(20, None), 300.0, 200.0);
    // The thumb: 300 of 1200 shows, so a quarter of the track, at the left,
    // in the gutter under the thumbnails.
    let y = 40.0 + crate::layout::SCROLL_GUTTER - 4.0;
    assert!(press(&mut ui, 10.0, y, true).is_empty(), "the bar, not a thumbnail");
    ui.input(&Input::PointerMoved { x: 110.0, y });
    press(&mut ui, 110.0, y, false);
    // 100 of the 225 the thumb can travel: 4/9 of the 900 there is to see.
    assert!((ui.scroll_offset() - 400.0).abs() < 0.5, "{}", ui.scroll_offset());
    let m = ui.meaning().into_iter().find(|m| m.name == "Strip").unwrap();
    assert_eq!(m.scroll, Some(44));
}

#[test]
fn a_finger_scrolls_a_sideways_place() {
    let mut ui = laid(strip(20, None), 300.0, 200.0);
    let t = |phase, x| Input::Touch { id: 3, phase, x, y: 20.0 };
    ui.input(&t(Phase::Down, 200.0));
    ui.input(&t(Phase::Moved, 190.0));
    ui.input(&t(Phase::Moved, 170.0));
    assert_eq!(ui.scroll_offset(), 30.0, "from where it came down, once past the slop");
    assert!(ui.input(&t(Phase::Up, 170.0)).messages.is_empty(), "a drag, not a press");
}

#[test]
fn the_mark_moved_is_kept_in_view() {
    // Across: the shown thumbnail, the same one each layout, the mark moving.
    let mut ui = laid(strip(20, Some(0)), 300.0, 200.0);
    assert_eq!(ui.scroll_offset(), 0.0);
    ui.layout(strip(20, Some(15)), 300.0, 200.0, &mut Fixed, 10.0);
    let t = bounds(&ui, "t15");
    assert!(t.x >= 0.0 && t.x + t.w <= 300.0, "in sight: {t:?}");
    // Moved away by hand, laid out again with the mark where it was: left be.
    ui.input(&Input::Scroll { x: 20.0, y: 20.0, dx: 0.0, dy: -15000.0, wheel: true });
    ui.layout(strip(20, Some(15)), 300.0, 200.0, &mut Fixed, 10.0);
    assert_eq!(ui.scroll_offset(), 0.0, "only when the mark moves");
    // Down: a list's chosen row, keyed by its place (not new each move).
    let list = |mark: u64| {
        scroll(column(
            (0..40)
                .map(|i| {
                    let b = button(label(format!("r{i}"))).name(format!("r{i}")).key(i).height(Length::Fixed(20.0));
                    if i == mark { b.keep_in_view() } else { b }
                })
                .collect(),
        ))
    };
    let mut ui = laid(list(0), 200.0, 100.0);
    ui.layout(list(30), 200.0, 100.0, &mut Fixed, 10.0);
    let r = bounds(&ui, "r30");
    assert!(r.y >= 0.0 && r.y + r.h <= 100.0, "in sight: {r:?}");
}

/// A part chooser: the app says what a point is over, the toolkit gives the
/// shape (the crosshair outside, the hand inside, arrows on an edge), and a
/// press keeps the shape it began with until it is let go.
#[test]
fn a_part_chooser_gives_the_shape_for_what_is_under_the_pointer() {
    use vergence_ui::{Cursor, Edges};
    // A part from 40 to 60 across, edges 2 points wide; the drawing at the top left.
    let root = drawing(|_, _, _, _| {})
        .part_chooser(|x, _| match x {
            x if (38.0..42.0).contains(&x) => Over::Edge(Edges { left: true, ..Default::default() }),
            x if (42.0..58.0).contains(&x) => Over::Inside,
            _ => Over::Outside,
        })
        .width(Length::Fixed(100.0))
        .height(Length::Fixed(100.0));
    let mut ui = laid(root, 100.0, 100.0);
    let shape = |ui: &mut Ui<Msg>, x: f32| ui.input(&Input::PointerMoved { x, y: 50.0 }).cursor;
    assert_eq!(shape(&mut ui, 10.0), Some(Cursor::Crosshair), "outside: a new part");
    assert_eq!(shape(&mut ui, 50.0), Some(Cursor::Grab), "inside: the open hand");
    let left = Cursor::Resize(Edges { left: true, ..Default::default() });
    assert_eq!(shape(&mut ui, 40.0), Some(left), "on the left edge: its arrows");
    // Pressed inside: the closed hand, kept wherever the part is pulled to.
    press(&mut ui, 50.0, 50.0, true);
    assert_eq!(shape(&mut ui, 50.0), Some(Cursor::Grabbing));
    assert_eq!(shape(&mut ui, 90.0), Some(Cursor::Grabbing), "kept past the part");
    press(&mut ui, 90.0, 50.0, false);
    assert_eq!(shape(&mut ui, 90.0), Some(Cursor::Crosshair), "let go: what is there again");
    // Pressed on the edge: its arrows, kept past the other side.
    press(&mut ui, 40.0, 50.0, true);
    assert_eq!(shape(&mut ui, 70.0), Some(left));
    press(&mut ui, 70.0, 50.0, false);
    // A button in front of the part: its own arrow, over and pressed.
    let root = stack(vec![
        drawing(|_, _, _, _| {})
            .part_chooser(|_, _| Over::Inside)
            .width(Length::Fixed(100.0))
            .height(Length::Fixed(100.0)),
        button(label("In front")).on_press(Msg::A).name("In front").width(Length::Fixed(40.0)),
    ]);
    let mut ui = laid(root, 100.0, 100.0);
    let b = bounds(&ui, "In front");
    let (bx, by) = (b.x + 2.0, b.y + 2.0);
    assert_eq!(ui.input(&Input::PointerMoved { x: bx, y: by }).cursor, Some(Cursor::Default), "the button's");
    press(&mut ui, bx, by, true);
    assert_eq!(ui.input(&Input::PointerMoved { x: bx, y: by }).cursor, Some(Cursor::Default), "pressed: still");
    press(&mut ui, bx, by, false);
    assert_eq!(ui.input(&Input::PointerMoved { x: 90.0, y: 90.0 }).cursor, Some(Cursor::Grab), "beside it: the part");
    // No edges given is no edge: the arrow.
    assert_eq!(Over::Edge(Edges::default()).cursor(false), Cursor::Default);
    assert_eq!(Over::Nothing.cursor(true), Cursor::Default);
}

#[test]
fn a_fixed_width_never_cuts_a_choice_short() {
    let long = "The screen under the pointer, and a good deal more besides".to_string();
    let ui = laid(
        row(vec![
            choice(vec!["One".into(), long], Some(0), Msg::Pick).width(Length::Fixed(120.0)).name("Long"),
            choice(vec!["A".into(), "B".into()], Some(0), Msg::Pick).width(Length::Fixed(120.0)).name("Short"),
        ]),
        1200.0,
        200.0,
    );
    assert!(bounds(&ui, "Long").w > 200.0, "widened to its longest option: {:?}", bounds(&ui, "Long"));
    assert_eq!(bounds(&ui, "Short").w, 120.0, "a short one keeps its fixed width");
    // Within the room it has: never wider than the window.
    let tight =
        laid(choice(vec!["x".repeat(400)], Some(0), Msg::Pick).width(Length::Fixed(120.0)).name("Huge"), 300.0, 100.0);
    assert!(bounds(&tight, "Huge").w <= 300.0, "{:?}", bounds(&tight, "Huge"));
}

/// Rich text (editor milestone 4, step 2): a word is kept whole across
/// spans, lines break at spaces, and a word wider than the line is broken.
#[test]
fn rich_text_breaks_as_one_text_across_its_spans() {
    // Fixed measures 5 to a character at size 10: 10 characters to a line of 50.
    let spans = vec![
        crate::Span::new("aaaa bbbb"),
        crate::Span { weight: 700, ..crate::Span::new("cccc") },
        crate::Span::new(", dd"),
    ];
    let ui = laid(column(vec![crate::rich(spans).width(Length::Fixed(50.0))]), 200.0, 200.0);
    // "aaaa" / "bbbbcccc," (one word, two spans) / "dd": three lines of 12.5.
    assert_eq!(bounds(&ui, "aaaa bbbbcccc, dd").h, 38.0);
    let long = crate::rich::<Msg>(vec![crate::Span::new("x".repeat(30))]).width(Length::Fixed(50.0));
    let ui = laid(column(vec![long]), 200.0, 200.0);
    assert_eq!(bounds(&ui, &"x".repeat(30)).h, 38.0, "thirty characters, ten to a line");
    let code = crate::rich::<Msg>(vec![crate::Span::new("one two three four\nfive")]).unwrapped();
    let ui = laid(column(vec![code]), 50.0, 200.0);
    assert_eq!(bounds(&ui, "one two three four five").h, 25.0, "unwrapped: only the line break breaks it");
}

/// A rich text's links: pressed and let go on, one sends its number; agents
/// see them as the text's items and follow one by its words (Choose).
#[test]
fn rich_text_links_are_pressed_and_chosen() {
    use vergence_ui::Action;
    let spans = vec![
        crate::Span::new("see "),
        crate::Span { link: Some(3), ..crate::Span::new("the docs") },
        crate::Span::new(" now"),
    ];
    let page = || column(vec![crate::rich(spans.clone()).heading(2).on_link(Msg::Pick)]);
    let mut ui = laid(page(), 300.0, 100.0);
    let m = ui.meaning().into_iter().find(|m| m.name == "see the docs now").expect("the text's meaning");
    assert_eq!(
        (m.role, m.value.as_deref(), m.items.clone()),
        ("heading", Some("level 2"), vec!["the docs".to_string()])
    );
    // "see " is 20 wide: the link runs from 20 to 60 on the first line.
    assert!(press(&mut ui, 30.0, 5.0, true).is_empty());
    assert_eq!(press(&mut ui, 30.0, 5.0, false), vec![Msg::Pick(3)]);
    // Pressed on the link, let go off it: nothing.
    press(&mut ui, 30.0, 5.0, true);
    assert!(press(&mut ui, 10.0, 5.0, false).is_empty());
    assert_eq!(act(&mut ui, "see the docs now", Action::Choose("the docs".into())), Ok(vec![Msg::Pick(3)]));
    assert!(act(&mut ui, "see the docs now", Action::Choose("elsewhere".into())).is_err());
}

/// A Markdown document drawn: its links numbered as `links` numbers them,
/// across blocks, so a program finds the address a press sends.
#[test]
fn a_markdown_documents_links_match_their_numbers() {
    use vergence_ui::Action;
    let doc = vergence_markdown::parse("# Title with [one](https://a.example)\n\nText and [two](https://b.example).\n");
    let links = crate::markdown::links(&doc);
    assert_eq!(links, vec!["https://a.example".to_string(), "https://b.example".to_string()]);
    let handlers = crate::markdown::Handlers {
        on_link: std::rc::Rc::new(Msg::Pick),
        on_hover: None,
        on_line: None,
        picture: None,
    };
    let mut ui = laid(crate::markdown::view(&doc, crate::markdown::Look::default(), handlers), 600.0, 400.0);
    assert_eq!(act(&mut ui, "Text and two.", Action::Choose("two".into())), Ok(vec![Msg::Pick(1)]));
    assert_eq!(act(&mut ui, "Title with one", Action::Choose("one".into())), Ok(vec![Msg::Pick(0)]));
    assert!(ui.meaning().iter().any(|m| m.role == "heading" && m.name == "Title with one"));
}

/// A picture left to size itself (editor milestone 4: a Markdown preview's)
/// takes its own shape, no wider than its place.
#[test]
fn a_picture_sizes_itself_to_its_place() {
    let img = std::sync::Arc::new(vergence_scene::Image { width: 1000, height: 500, rgba: vec![0; 1000 * 500 * 4] });
    let page = |w: f32| {
        laid(
            crate::scroll(
                crate::panel(column(vec![
                    crate::row(vec![
                        crate::picture(img.clone())
                            .width(Length::Shrink)
                            .height(Length::Shrink)
                            .max_width(640.0)
                            .name("pic"),
                    ])
                    .wrap(),
                ]))
                .padding(10.0)
                .width(Length::FILL),
            )
            .width(Length::Fixed(w))
            .height(Length::FILL),
            w,
            900.0,
        )
    };
    let small = page(300.0);
    let b = bounds(&small, "pic");
    assert!(b.w <= 280.0 && (b.h - b.w / 2.0).abs() < 1.0, "in 300: {b:?}");
    let wide = page(1200.0);
    let b = bounds(&wide, "pic");
    assert_eq!((b.w, b.h), (640.0, 320.0), "capped at its most");
}

/// A cut name shows its whole text once the pointer has rested on it; one
/// that fits never does, and a press puts it away until the pointer goes
/// to something else.
#[test]
fn a_cut_label_shows_its_whole_text_to_a_pointer_that_rests() {
    let long = "a name much too long for its place.txt";
    let tree = || {
        column(vec![
            label(long).elide().tip().width(Length::Fixed(80.0)),
            label("short").elide().tip().width(Length::Fixed(80.0)),
            label(long).elide().width(Length::Fixed(80.0)),
        ])
    };
    let mut ui = laid(tree(), 200.0, 100.0);
    let later = || std::time::Instant::now() + std::time::Duration::from_secs(1);
    ui.input(&Input::PointerMoved { x: 20.0, y: 5.0 });
    assert!(ui.next_timer().is_some(), "woken for the tip");
    ui.advance(std::time::Instant::now());
    assert_eq!(ui.tip_shown(), None, "not at once");
    ui.advance(later());
    assert_eq!(ui.tip_shown(), Some(long));
    press(&mut ui, 20.0, 5.0, true);
    press(&mut ui, 20.0, 5.0, false);
    ui.input(&Input::PointerMoved { x: 21.0, y: 5.0 });
    ui.advance(later());
    assert_eq!(ui.tip_shown(), None, "a press put it away");
    // One that fits, and one that did not ask for a tip.
    for y in [18.0, 30.0] {
        ui.input(&Input::PointerMoved { x: 20.0, y });
        ui.advance(later());
        assert_eq!(ui.tip_shown(), None, "at {y}");
    }
    // Back to the first; then the tree laid out without it: gone.
    ui.input(&Input::PointerMoved { x: 20.0, y: 5.0 });
    ui.advance(later());
    assert_eq!(ui.tip_shown(), Some(long));
    ui.layout(label("other"), 200.0, 100.0, &mut Fixed, 10.0);
    ui.advance(later());
    assert_eq!(ui.tip_shown(), None);
}

/// A drawing's own tips: the places it filled in as it drew.
#[test]
fn a_drawing_gives_the_places_of_its_tips() {
    let tips = crate::Tips::default();
    tips.borrow_mut().push((Rect::new(10.0, 10.0, 50.0, 20.0), "whole".into()));
    let tree = drawing(|_, _, _, _| {}).tips(tips).height(Length::FILL);
    let mut ui = laid(tree, 200.0, 100.0);
    let later = || std::time::Instant::now() + std::time::Duration::from_secs(1);
    ui.input(&Input::PointerMoved { x: 100.0, y: 80.0 });
    ui.advance(later());
    assert_eq!(ui.tip_shown(), None);
    ui.input(&Input::PointerMoved { x: 30.0, y: 20.0 });
    ui.advance(later());
    assert_eq!(ui.tip_shown(), Some("whole"));
    ui.input(&Input::PointerLeft);
    assert_eq!(ui.tip_shown(), None);
}

/// Files chosen by a box: which rows, from where, and what a click is.
#[test]
fn a_box_chooses_what_it_touches() {
    #[derive(Debug, Clone, PartialEq)]
    enum M {
        Press(usize),
        Pull(usize),
        Box(Boxing),
    }
    // Ten rows of 20 in a place 100 high: the name 20 wide from the left.
    let rows = (0..10usize)
        .map(|k| {
            button(label("name").width(Length::FILL).handle())
                .padding(0.0)
                .on_press(M::Press(k))
                .on_drag(M::Pull(k))
                .boxed(k)
                .pulled_by_handles()
                .width(Length::FILL)
                .height(Length::Fixed(20.0))
        })
        .collect();
    let mut ui: Ui<M> = Ui::new();
    let tree = scroll(column(rows).width(Length::FILL)).on_box(M::Box);
    ui.layout(tree, 200.0, 100.0, &mut Fixed, 10.0);
    let mods = Modifiers::default();
    let button = |ui: &mut Ui<M>, x, y, pressed| {
        ui.input(&Input::Button { button: MouseButton::Left, pressed, x, y, modifiers: mods }).messages
    };
    let to = |ui: &mut Ui<M>, x, y| ui.input(&Input::PointerMoved { x, y });
    // By its name, a row is pulled away.
    button(&mut ui, 5.0, 8.0, true);
    assert_eq!(to(&mut ui, 5.0, 30.0).messages, [M::Pull(0)]);
    button(&mut ui, 5.0, 30.0, false);
    // A click on the rest of it is still a click.
    button(&mut ui, 120.0, 30.0, true);
    assert!(to(&mut ui, 122.0, 31.0).messages.is_empty());
    assert_eq!(button(&mut ui, 122.0, 31.0, false), [M::Press(1)]);
    // Pulled from there: a box.
    button(&mut ui, 120.0, 30.0, true);
    assert_eq!(to(&mut ui, 110.0, 50.0).messages, [M::Box(Boxing::Begin), M::Box(Boxing::Over(vec![1, 2]))]);
    assert!(to(&mut ui, 100.0, 51.0).messages.is_empty(), "nothing new");
    // The wheel turned meanwhile: it stays by the row it began at.
    let r = ui.input(&Input::Scroll { x: 100.0, y: 51.0, dx: 0.0, dy: 10.0, wheel: true });
    assert_eq!(r.messages, [M::Box(Boxing::Over(vec![1, 2, 3, 4]))]);
    assert_eq!(button(&mut ui, 100.0, 51.0, false), [M::Box(Boxing::Done(Some(4)))]);
    // Past the foot it scrolls to the end, one repeated move at a time.
    button(&mut ui, 120.0, 30.0, true);
    let mut last = Vec::new();
    let mut r = to(&mut ui, 120.0, 150.0);
    for _ in 0..200 {
        last.extend(r.messages);
        let Some(after) = r.recheck else { break };
        std::thread::sleep(after);
        let (x, y) = ui.recheck_at().unwrap();
        r = to(&mut ui, x, y);
    }
    assert_eq!(last.last(), Some(&M::Box(Boxing::Over(vec![3, 4, 5, 6, 7, 8, 9]))));
    // Given up with Escape: the button still held does nothing more.
    assert_eq!(ui.box_cancel().messages, [M::Box(Boxing::Canceled)]);
    assert!(to(&mut ui, 120.0, 20.0).messages.is_empty());
    assert!(button(&mut ui, 120.0, 20.0, false).is_empty());
}

#[test]
fn a_box_from_the_ground_and_a_plain_click_there() {
    #[derive(Debug, Clone, PartialEq)]
    enum M {
        Box(Boxing),
    }
    // Two cells of 60, a handle 20 square in each at its left, halfway down.
    let cell = |k: usize| {
        button(row(vec![space().width(Length::Fixed(20.0)).height(Length::Fixed(20.0)).handle()]))
            .padding(0.0)
            .on_press(M::Box(Boxing::Ground))
            .boxed_by_handles(k)
            .width(Length::Fixed(60.0))
            .height(Length::Fixed(60.0))
    };
    let mut ui: Ui<M> = Ui::new();
    let tree = scroll(row(vec![cell(0), cell(1)]).width(Length::FILL)).on_box(M::Box);
    ui.layout(tree, 200.0, 200.0, &mut Fixed, 10.0);
    let button = |ui: &mut Ui<M>, x, y, pressed| {
        let modifiers = Modifiers::default();
        ui.input(&Input::Button { button: MouseButton::Left, pressed, x, y, modifiers }).messages
    };
    button(&mut ui, 150.0, 150.0, true);
    assert_eq!(button(&mut ui, 151.0, 150.0, false), [M::Box(Boxing::Ground)]);
    button(&mut ui, 150.0, 150.0, true);
    // Over the second cell, but short of its handle.
    let r = ui.input(&Input::PointerMoved { x: 65.0, y: 50.0 });
    assert_eq!(r.messages, [M::Box(Boxing::Begin)]);
    let r = ui.input(&Input::PointerMoved { x: 65.0, y: 30.0 });
    assert_eq!(r.messages, [M::Box(Boxing::Over(vec![1]))]);
    // The keyboard gone elsewhere: it is done.
    assert_eq!(ui.input(&Input::Focus(false)).messages, [M::Box(Boxing::Done(Some(1)))]);
}

/// A word spelled wrong is marked in a plain field and not in a search: names
/// and parts of words are what is looked for there.
#[test]
fn a_search_is_not_spell_checked() {
    let mut fonts = vergence_text::Fonts::system();
    if vergence_spell::speller().is_none() {
        return;
    }
    let mut marks = |search: bool| {
        let f = field("qwxzv ", Msg::Text).width(Length::Fixed(200.0));
        let mut ui = laid(if search { f.search() } else { f }, 300.0, 60.0);
        let mut scene = Scene::new(300.0, 60.0);
        ui.draw(&mut scene, &mut fonts, &Theme::default());
        let red = vergence_scene::Color::rgb(214, 40, 40);
        let dark = vergence_scene::Color::rgb(255, 99, 92);
        scene
            .commands
            .iter()
            .filter(|c| matches!(c, vergence_scene::Command::Line { color, .. } if *color == red || *color == dark))
            .count()
    };
    assert!(marks(false) > 0, "a plain field marks it");
    assert_eq!(marks(true), 0, "a search does not");
}
