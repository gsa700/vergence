//! Edit's window's tests (main.rs's `mod tests`).

use super::*;
use crate::save::suggested_name;

#[test]
fn prose_is_told_from_code_by_its_name() {
    use std::path::Path;
    assert!(is_prose(None), "untitled");
    for p in ["notes.md", "README", "Vergence-wishlist-2", "a.TXT", "doc.rst"] {
        assert!(is_prose(Some(Path::new(p))), "{p}");
    }
    for p in ["main.rs", "index.html", "app.py", "page.php", "desktop.toml", ".zshrc"] {
        assert!(!is_prose(Some(Path::new(p))), "{p}");
    }
}

fn shared() -> SharedRef {
    Rc::new(RefCell::new(Shared {
        windows: Vec::new(),
        transfers: Vec::new(),
        inbox: Arc::new(Mutex::new(Vec::new())),
        listener: Arc::new(Mutex::new(None)),
        next_tab: 0,
        snaps: Vec::new(),
        pending: Vec::new(),
        held: Vec::new(),
        settled: Vec::new(),
        keeper: keep::Keeper::new(keep::dir()),
    }))
}

#[test]
fn untitled_documents_are_numbered_and_a_file_replaces_an_empty_one() {
    let mut w = EditWindow::new(shared(), Vec::new());
    assert_eq!(w.tabs.len(), 1);
    assert_eq!(w.tabs[0].name(), "Untitled");
    let t = w.untitled_tab();
    assert_eq!(t.name(), "Untitled 2");
    w.tabs.push(t);
    w.tabs.remove(0);
    assert_eq!(w.untitled_tab().name(), "Untitled", "a number given back is used again");
    w.tabs.clear();
    let fresh = w.untitled_tab();
    w.tabs.push(fresh);
    let dir = std::env::temp_dir().join(format!("vergence-edit-main-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("tabbed.txt");
    std::fs::write(&p, "a\n\tb\n\tc\n").unwrap();
    w.open_files(std::slice::from_ref(&p));
    assert_eq!(w.tabs.len(), 1, "the empty Untitled gave way");
    assert_eq!(w.tabs[0].name(), "tabbed.txt");
    assert!(!w.tabs[0].doc.borrow().options().spaces, "a file indented with tabs keeps tabs");
    assert!(!w.tabs[0].modified());
    // Opening it again brings the same tab forward.
    w.open_files(std::slice::from_ref(&p));
    assert_eq!(w.tabs.len(), 1);
    w.tabs[0].doc.borrow_mut().insert("x");
    assert!(w.tabs[0].modified());
    assert!(w.save(w.tabs[0].id));
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "xa\n\tb\n\tc\n");
    assert!(!w.tabs[0].modified());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_new_document_is_named_by_its_first_words() {
    let w = EditWindow::new(shared(), Vec::new());
    let t = &w.tabs[0];
    assert_eq!(suggested_name(t), "Untitled.txt");
    t.doc.borrow_mut().insert("\n  Shopping list: eggs/milk, and a great many other things to get\nmore");
    assert_eq!(suggested_name(t), "Shopping list eggsmilk, and a great many.txt");
}

#[test]
fn a_window_is_kept_and_put_back_with_its_unsaved_work() {
    let dir = std::env::temp_dir().join(format!("vergence-edit-keep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("saved.txt");
    std::fs::write(&p, "one\ntwo\nthree\n").unwrap();
    let mut w = EditWindow::new(shared(), Vec::new());
    w.tabs[0].doc.borrow_mut().insert("a note not saved");
    w.open_files(std::slice::from_ref(&p));
    w.tabs[1]
        .doc
        .borrow_mut()
        .set_selection(vergence_widgets::edit::Pos::new(2, 1), vergence_widgets::edit::Pos::new(2, 1));
    w.token = "tok".into();
    let snap = w.snap();
    assert_eq!(snap.tabs.len(), 2);
    assert_eq!(snap.tabs[0].text.as_deref(), Some("a note not saved"));
    assert_eq!(snap.tabs[1].text, None, "a saved file is read again, not copied");
    let back = EditWindow::from_snap(shared(), &snap);
    assert_eq!(back.token, "tok");
    assert_eq!(back.tabs[0].name(), "Untitled");
    assert!(back.tabs[0].modified(), "unsaved work stays unsaved");
    assert_eq!(back.tabs[0].doc.borrow().text(), "a note not saved");
    assert_eq!(back.tabs[1].doc.borrow().caret(), vergence_widgets::edit::Pos::new(2, 1));
    assert_eq!(back.front, back.tabs[1].id, "the file was in front");
    // An empty Untitled is not kept.
    let empty = EditWindow::new(shared(), Vec::new());
    assert!(empty.snap().tabs.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_changed_on_disk_is_read_again_or_asked_about() {
    let dir = std::env::temp_dir().join(format!("vergence-edit-disk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("watched.txt");
    std::fs::write(&p, "first\n").unwrap();
    let mut w = EditWindow::new(shared(), Vec::new());
    w.open_files(std::slice::from_ref(&p));
    assert!(!w.check_disk(), "nothing changed");
    std::fs::write(&p, "second, longer\n").unwrap();
    assert!(w.check_disk());
    assert_eq!(w.tabs[0].doc.borrow().text(), "second, longer\n", "no changes here: read again");
    w.tabs[0].doc.borrow_mut().insert("mine ");
    std::fs::write(&p, "third, longer still\n").unwrap();
    assert!(w.check_disk());
    assert!(w.tabs[0].changed_on_disk, "changes here: asked");
    assert!(w.tabs[0].doc.borrow().text().starts_with("mine "));
    assert!(w.go_to("1:3"));
    assert_eq!(w.tabs[0].doc.borrow().caret(), vergence_widgets::edit::Pos::new(0, 2));
    assert!(!w.go_to("zero"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn closing_removes_tabs_and_moves_the_front() {
    let mut w = EditWindow::new(shared(), Vec::new());
    let (a, b) = (w.untitled_tab(), w.untitled_tab());
    let (ida, idb) = (a.id, b.id);
    w.tabs.push(a);
    w.tabs.push(b);
    w.front = ida;
    w.remove_tab(ida);
    assert_eq!(w.front, idb, "the next tab comes to the front");
    w.step_tab(1);
    assert_eq!(w.front, w.tabs[0].id, "and round");
}

#[test]
fn unsaved_work_put_back_over_a_file_changed_since_says_so() {
    let dir = std::env::temp_dir().join(format!("vergence-edit-newer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (p, same) = (dir.join("notes.txt"), dir.join("same.txt"));
    std::fs::write(&p, "first\n").unwrap();
    std::fs::write(&same, "same\n").unwrap();
    // Named, but not there yet: another program makes it before the next start.
    let made = dir.join("made.txt");
    let mut w = EditWindow::new(shared(), Vec::new());
    w.open_files(&[p.clone(), same, made.clone()]);
    for t in &w.tabs {
        t.doc.borrow_mut().insert("mine ");
    }
    keep::Store::new(keep::dir()).save(&[w.snap()]).unwrap();
    std::fs::write(&p, "newer, from elsewhere\n").unwrap();
    std::fs::write(&made, "made elsewhere\n").unwrap();
    let mut back = EditWindow::from_snap(shared(), &keep::load().windows[0]);
    assert_eq!(back.tabs[0].doc.borrow().text(), "mine first\n");
    assert!(back.tabs[0].changed_on_disk, "the newer file is asked about");
    assert!(!back.tabs[1].changed_on_disk, "a file as it was is not");
    assert!(back.tabs[2].changed_on_disk, "a file made since is asked about");
    // Ended again before an answer: still asked about.
    let again = EditWindow::from_snap(shared(), &back.snap());
    assert!(again.tabs[0].changed_on_disk);
    // Answered (saved over it): no longer.
    assert!(back.save(back.tabs[0].id));
    back.tabs[0].doc.borrow_mut().insert("more ");
    assert!(!EditWindow::from_snap(shared(), &back.snap()).tabs[0].changed_on_disk);
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(keep::dir().unwrap()).unwrap();
}

/// What is kept on disk, once it is written.
fn kept(s: &SharedRef) -> Vec<keep::WindowSnap> {
    s.borrow().keeper.wait(std::time::Duration::from_secs(20));
    keep::load().windows
}

/// A window with a number, as the toolkit gives it, and what it keeps written.
fn opened(shared: &SharedRef, id: u32, token: &str) -> EditWindow {
    let mut w = EditWindow::new(shared.clone(), Vec::new());
    w.opened(id);
    w.token_given(token);
    w
}

/// The question showing is answered, as its window does it.
fn answer(w: &mut EditWindow, a: Answer) {
    w.asking.as_ref().expect("a question").answer.set(Some(a));
    w.woken(&mut Window::default());
}

#[test]
fn answers_given_at_an_exit_are_kept() {
    let dir = std::env::temp_dir().join(format!("vergence-edit-exit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let paths = ["dropped.txt", "saved.txt", "clean.txt", "open.txt"].map(|n| dir.join(n));
    for p in &paths {
        std::fs::write(p, "old\n").unwrap();
    }
    let s = shared();
    let mut w = opened(&s, 1, "tok");
    w.open_files(&paths);
    for i in [0, 1, 3] {
        w.tabs[i].doc.borrow_mut().insert("new ");
    }
    // Typed just before the exit: kept without waiting for the timer.
    w.session_ending();
    assert_eq!(kept(&s)[0].tabs[0].text.as_deref(), Some("new old\n"));
    assert!(!w.close_asked(&mut Window::default()), "asked about");
    answer(&mut w, Answer::Discard);
    answer(&mut w, Answer::Save);
    // The last question not answered yet: a power cut now loses nothing, and
    // brings back nothing already answered.
    let texts = |k: &keep::WindowSnap| k.tabs.iter().map(|t| t.text.as_deref().map(String::from)).collect::<Vec<_>>();
    let now = kept(&s);
    assert_eq!(texts(&now[0]), [None, None, None, Some("new old\n".to_string())]);
    answer(&mut w, Answer::Discard);
    w.closed();
    let kept = kept(&s);
    assert_eq!(kept.len(), 1, "closed for the exit: the window is kept");
    assert_eq!(kept[0].token, "tok");
    assert_eq!(kept[0].tabs.iter().filter_map(|t| t.path.clone()).collect::<Vec<_>>(), paths, "every file comes back");
    assert_eq!(texts(&kept[0]), [None, None, None, None], "none of them as unsaved work");
    assert_eq!(std::fs::read_to_string(&paths[0]).unwrap(), "old\n");
    assert_eq!(std::fs::read_to_string(&paths[1]).unwrap(), "new old\n");
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(keep::dir().unwrap()).unwrap();
}

#[test]
fn an_exit_called_off_keeps_what_is_still_open() {
    let s = shared();
    let mut w = opened(&s, 1, "tok");
    w.tabs[0].doc.borrow_mut().insert("one");
    let t = w.untitled_tab();
    t.doc.borrow_mut().insert("two");
    w.tabs.push(t);
    w.session_ending();
    assert!(!w.close_asked(&mut Window::default()));
    answer(&mut w, Answer::Discard);
    answer(&mut w, Answer::Cancel);
    let kept = kept(&s);
    assert_eq!(kept[0].tabs.len(), 1, "{kept:?}");
    assert_eq!(kept[0].tabs[0].text.as_deref(), Some("two"));
    std::fs::remove_dir_all(keep::dir().unwrap()).unwrap();
}

#[test]
fn a_tab_on_its_way_to_another_window_is_kept_all_the_way() {
    let s = shared();
    let (mut from, mut into) = (opened(&s, 1, "from"), opened(&s, 2, "into"));
    from.tabs[0].doc.borrow_mut().insert("unsaved");
    from.keep_now();
    let held = || kept(&s).iter().flat_map(|w| &w.tabs).filter(|t| t.text.as_deref() == Some("unsaved")).count();
    assert_eq!(held(), 1);
    // Its only tab: the window it leaves closes before the other has it.
    from.on_tab(TabEvent::Join { tab: from.tabs[0].id, into: 2, to: 0 }, &mut Window::default());
    from.closed();
    assert_eq!(held(), 1, "between the windows");
    into.woken(&mut Window::default());
    assert_eq!(held(), 1, "taken by the other");
    assert_eq!(kept(&s).len(), 1);
    std::fs::remove_dir_all(keep::dir().unwrap()).unwrap();
}

/// How many tabs with the text "unsaved" are kept on disk now.
fn unsaved_kept(s: &SharedRef) -> usize {
    kept(s).iter().flat_map(|w| &w.tabs).filter(|t| t.text.as_deref() == Some("unsaved")).count()
}

#[test]
fn windows_still_to_come_back_stay_kept() {
    let one = |token: &str, text: &str| keep::WindowSnap {
        token: token.into(),
        tabs: vec![keep::TabSnap { untitled: 1, text: Some(text.into()), ..Default::default() }],
        ..Default::default()
    };
    let all = [one("a", "first"), one("b", "second"), one("c", "third")];
    keep::Store::new(keep::dir()).save(&all).unwrap();
    let s = shared();
    let mut last = kept(&s);
    let first = last.remove(0);
    s.borrow_mut().pending = last;
    let texts = || {
        let mut t: Vec<String> =
            kept(&s).iter().flat_map(|w| &w.tabs).filter_map(|t| t.text.as_deref().map(String::from)).collect();
        t.sort();
        t
    };
    // The first window writes what it keeps before the others are open.
    let mut w = EditWindow::from_snap(s.clone(), &first);
    w.opened(1);
    w.token_given("a");
    assert_eq!(texts(), ["first", "second", "third"]);
    // The others made, but without their numbers yet.
    w.woken(&mut Window::default());
    w.keep_now();
    assert_eq!(texts(), ["first", "second", "third"]);
    std::fs::remove_dir_all(keep::dir().unwrap()).unwrap();
}

#[test]
fn a_tab_taken_by_another_window_is_kept_at_once() {
    let s = shared();
    let (mut from, mut into) = (opened(&s, 1, "from"), opened(&s, 2, "into"));
    let t = from.untitled_tab();
    from.tabs.push(t);
    from.tabs[0].doc.borrow_mut().insert("unsaved");
    from.keep_now();
    from.on_tab(TabEvent::Join { tab: from.tabs[0].id, into: 2, to: 0 }, &mut Window::default());
    assert_eq!(unsaved_kept(&s), 1, "in one of them, not both");
    into.woken(&mut Window::default());
    // The window it left writes before the other's second is over.
    from.keep_now();
    assert_eq!(unsaved_kept(&s), 1);
    std::fs::remove_dir_all(keep::dir().unwrap()).unwrap();
}

#[test]
fn a_tab_pulled_out_is_kept_before_its_window_opens() {
    let s = shared();
    let mut from = opened(&s, 1, "from");
    let t = from.untitled_tab();
    from.tabs.push(t);
    from.tabs[0].doc.borrow_mut().insert("unsaved");
    from.keep_now();
    let out = TabEvent::Out { tab: from.tabs[0].id, place: vergence_ui::BarPlace::Anywhere };
    from.on_tab(out, &mut Window::default());
    from.keep_now();
    assert_eq!(unsaved_kept(&s), 1);
    // Its window has its number and keeps it itself: once, not twice.
    let mut w = EditWindow::new(s.clone(), Vec::new());
    w.tabs[0].doc.borrow_mut().insert("unsaved");
    w.held = s.borrow().held.first().map(|(k, _)| *k);
    w.opened(2);
    w.token_given("out");
    assert_eq!(unsaved_kept(&s), 1);
    std::fs::remove_dir_all(keep::dir().unwrap()).unwrap();
}

#[test]
fn a_crash_just_after_a_save_brings_back_the_file() {
    let dir = std::env::temp_dir().join(format!("vergence-edit-saved-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("notes.txt");
    std::fs::write(&p, "first\n").unwrap();
    let s = shared();
    let mut w = opened(&s, 1, "tok");
    w.open_files(std::slice::from_ref(&p));
    w.tabs[0].doc.borrow_mut().insert("mine ");
    w.keep_now();
    let before = kept(&s);
    assert_eq!(before[0].tabs[0].text.as_deref(), Some("mine first\n"));
    assert!(w.save(w.tabs[0].id));
    assert_eq!(kept(&s)[0].tabs[0].text, None, "kept as saved at once");
    // Ended between the file and that: the text kept is the file's.
    let back = EditWindow::from_snap(shared(), &before[0]);
    assert!(!back.tabs[0].modified() && !back.tabs[0].changed_on_disk);
    assert_eq!(back.tabs[0].doc.borrow().text(), "mine first\n");
    // Written by another program since: still unsaved work, asked about.
    std::fs::write(&p, "newer\n").unwrap();
    let back = EditWindow::from_snap(shared(), &before[0]);
    assert!(back.tabs[0].modified() && back.tabs[0].changed_on_disk);
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(keep::dir().unwrap()).unwrap();
}

#[test]
fn saving_over_a_file_changed_on_disk_asks_first() {
    let dir = std::env::temp_dir().join(format!("vergence-edit-over-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (p, other) = (dir.join("notes.txt"), dir.join("other.txt"));
    std::fs::write(&p, "first\n").unwrap();
    std::fs::write(&other, "other\n").unwrap();
    let on_disk = |p: &PathBuf| std::fs::read_to_string(p).unwrap();
    let win = &mut Window::default();
    let mut w = EditWindow::new(shared(), Vec::new());
    w.open_files(std::slice::from_ref(&p));
    let id = w.tabs[0].id;
    // As it was read: saved, nothing asked; and again after our own save.
    for _ in 0..2 {
        w.tabs[0].doc.borrow_mut().insert("a ");
        w.run(cmd::SAVE, win);
        assert!(w.asking.is_none() && !w.tabs[0].modified());
    }
    // Changed since, not noticed yet: seen as it is saved.
    w.tabs[0].doc.borrow_mut().insert("mine ");
    std::fs::write(&p, "newer\n").unwrap();
    assert!(!w.tabs[0].changed_on_disk);
    w.run(cmd::SAVE, win);
    assert_eq!(on_disk(&p), "newer\n", "asked, not written");
    answer(&mut w, Answer::Cancel);
    assert!(on_disk(&p) == "newer\n" && w.tabs[0].modified() && w.tabs[0].changed_on_disk);
    // Changed again while the question was open: asked about anew.
    w.run(cmd::SAVE, win);
    std::fs::write(&p, "newer still\n").unwrap();
    answer(&mut w, Answer::SaveAnyway);
    assert_eq!(on_disk(&p), "newer still\n");
    answer(&mut w, Answer::SaveAnyway);
    assert!(on_disk(&p).starts_with("a a mine ") && !w.tabs[0].modified() && !w.tabs[0].changed_on_disk);
    assert_eq!(w.tabs.len(), 1, "saved, not closed");
    // Save as over the same file asks too; over another the dialog has asked.
    w.tabs[0].doc.borrow_mut().insert("more ");
    std::fs::write(&p, "newest\n").unwrap();
    w.picked(Picking::SaveAs { tab: id, then_close: false }, vec![p.clone()], win);
    assert_eq!(on_disk(&p), "newest\n");
    answer(&mut w, Answer::SaveAs);
    assert!(w.picking.is_some(), "another name is asked for");
    w.picked(Picking::SaveAs { tab: id, then_close: false }, vec![other.clone()], win);
    assert!(w.asking.is_none() && on_disk(&other).contains("mine") && on_disk(&p) == "newest\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nothing_unsaved_is_not_tried_again_and_again() {
    let s = shared();
    let mut w = opened(&s, 1, "tok");
    let place = keep::dir().unwrap();
    kept(&s);
    std::fs::remove_dir_all(&place).unwrap();
    std::fs::write(&place, "").unwrap();
    w.keep_now();
    kept(&s);
    assert!(!s.borrow().keeper.failing());
    std::fs::remove_file(&place).unwrap();
}

#[test]
fn a_file_only_touched_is_not_asked_about() {
    let dir = std::env::temp_dir().join(format!("vergence-edit-touched-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("notes.txt");
    std::fs::write(&p, "first\n").unwrap();
    let mut later = std::time::SystemTime::now();
    let mut touch = || {
        later += std::time::Duration::from_secs(10);
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(later).unwrap();
    };
    let win = &mut Window::default();
    let mut w = EditWindow::new(shared(), Vec::new());
    w.open_files(std::slice::from_ref(&p));
    // The same as it was read, and then as it was saved here.
    for _ in 0..2 {
        w.tabs[0].doc.borrow_mut().insert("a ");
        touch();
        assert!(!w.check_disk() && !w.tabs[0].changed_on_disk);
        touch();
        w.run(cmd::SAVE, win);
        assert!(w.asking.is_none() && !w.tabs[0].modified());
    }
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "a a first\n");
    // Another text, as long.
    w.tabs[0].doc.borrow_mut().insert("mine ");
    std::fs::write(&p, "b b first\n").unwrap();
    touch();
    w.run(cmd::SAVE, win);
    assert!(w.asking.is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saving_over_a_newer_file_at_an_exit_asks_too() {
    let dir = std::env::temp_dir().join(format!("vergence-edit-over-exit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("notes.txt");
    std::fs::write(&p, "first\n").unwrap();
    let s = shared();
    let mut w = opened(&s, 1, "tok");
    w.open_files(std::slice::from_ref(&p));
    w.tabs[0].doc.borrow_mut().insert("mine ");
    std::fs::write(&p, "newer\n").unwrap();
    let ask_to_close = |w: &mut EditWindow| {
        w.session_ending();
        assert!(!w.close_asked(&mut Window::default()));
        answer(w, Answer::Save);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "newer\n", "asked, not written");
    };
    // The safe answer stops the exit here, the work kept.
    ask_to_close(&mut w);
    answer(&mut w, Answer::Cancel);
    assert!(w.closing.is_empty() && w.tabs[0].modified());
    assert_eq!(kept(&s)[0].tabs[0].text.as_deref(), Some("mine first\n"));
    ask_to_close(&mut w);
    answer(&mut w, Answer::SaveAnyway);
    assert!(w.tabs.is_empty(), "saved, and the closing went on");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "mine first\n");
    w.closed();
    assert_eq!(kept(&s)[0].tabs[0].text, None);
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(keep::dir().unwrap()).unwrap();
}

#[test]
fn one_question_at_a_time_and_a_closing_goes_on_after_it() {
    let dir = std::env::temp_dir().join(format!("vergence-edit-one-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let paths = ["a.txt", "b.txt", "c.txt"].map(|n| dir.join(n));
    let win = &mut Window::default();
    let mut w = EditWindow::new(shared(), Vec::new());
    for p in &paths {
        std::fs::write(p, "first\n").unwrap();
    }
    w.open_files(&paths);
    let ids: Vec<u32> = w.tabs.iter().map(|t| t.id).collect();
    for i in [0, 1] {
        w.tabs[i].doc.borrow_mut().insert("mine ");
        std::fs::write(&paths[i], "newer\n").unwrap();
    }
    w.save_or_ask(ids[0], win);
    let first = w.asking.as_ref().unwrap().answer.clone();
    w.save_or_ask(ids[1], win);
    w.save_or_ask(ids[0], win);
    assert!(Rc::ptr_eq(&first, &w.asking.as_ref().unwrap().answer), "the first question stays the one");
    assert!(w.tabs[1].modified(), "nothing written meanwhile");
    // A tab asked to close meanwhile goes once it is answered.
    w.close_tab(ids[2], win);
    assert_eq!(w.tabs.len(), 3);
    answer(&mut w, Answer::SaveAnyway);
    assert_eq!(w.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), ids[..2]);
    assert_eq!(std::fs::read_to_string(&paths[0]).unwrap(), "mine first\n");
    assert_eq!(std::fs::read_to_string(&paths[1]).unwrap(), "newer\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unsaved_work_that_cannot_be_kept_is_said_until_it_can() {
    let s = shared();
    let mut w = opened(&s, 1, "tok");
    let place = keep::dir().unwrap();
    kept(&s);
    // A file where the folder goes: nothing can be written there.
    let block = || {
        std::fs::remove_dir_all(&place).unwrap();
        std::fs::write(&place, "").unwrap();
    };
    let tried = |w: &mut EditWindow| {
        w.keep_now();
        kept(&s);
    };
    let win = &mut Window::default();
    block();
    w.tabs[0].doc.borrow_mut().insert("unsaved");
    tried(&mut w);
    assert!(s.borrow().keeper.failing());
    assert_eq!(w.not_kept_words(), None, "failed once: tried again first");
    // Mended by the next try: never said.
    std::fs::remove_file(&place).unwrap();
    tried(&mut w);
    assert!(!s.borrow().keeper.failing());
    // Failing still, some seconds on: said, with what and why.
    block();
    w.tabs[0].doc.borrow_mut().insert(" more");
    tried(&mut w);
    s.borrow().keeper.failing_for_long();
    tried(&mut w);
    let words = w.not_kept_words().expect("said");
    assert!(words.starts_with("Edit cannot keep a copy of the unsaved changes in “Untitled”. "), "{words}");
    assert!(w.watch_keeping(win), "the window is drawn with it");
    assert!(!w.watch_keeping(win), "once");
    // Another window has nothing to say, its own work not being in danger.
    assert_eq!(opened(&s, 2, "other").not_kept_words(), None);
    // Tried again by the timer, with nothing typed: gone.
    std::fs::remove_file(&place).unwrap();
    w.timer(RETRY_TIMER, win);
    let now = kept(&s);
    assert!(w.watch_keeping(win));
    assert_eq!(w.not_kept_words(), None);
    assert_eq!(now[0].tabs[0].text.as_deref(), Some("unsaved more"));
    std::fs::remove_dir_all(&place).unwrap();
}

#[test]
fn unsaved_work_put_aside_is_said_with_where_it_is() {
    let unread = |path: Option<&str>, name: &str| keep::Unread {
        of: Some((path.map(PathBuf::from), 1)),
        at: PathBuf::from("/state/edit").join(name),
    };
    assert_eq!(session::unread_words(&[]), None);
    let one = session::unread_words(&[unread(Some("/home/x/notes.txt"), "unread-1-text-a")]).unwrap();
    assert_eq!(
        one,
        "The unsaved changes in “notes.txt” could not be read back. \
         They were put aside, not removed: /state/edit/unread-1-text-a"
    );
    let two = session::unread_words(&[unread(None, "unread-1-text-a"), unread(None, "unread-1-text-b")]).unwrap();
    assert_eq!(
        two,
        "Unsaved work from last time could not be read back. \
         It was put aside, not removed: the files named “unread-…” in /state/edit"
    );
    let list = keep::Unread { of: None, at: "/state/edit/unread-1-session".into() };
    assert_eq!(
        session::unread_words(&[list]).unwrap(),
        "What Edit had open last time could not be read back. \
         The list was put aside, not removed: /state/edit/unread-1-session"
    );
    let mut w = EditWindow::new(shared(), Vec::new());
    w.unread = Some(one);
    w.notice = Some("another".into());
    w.update(Msg::DismissUnread, &mut Window::default());
    assert!(w.unread.is_none() && w.notice.is_some(), "each strip has its own OK");
}

#[test]
fn an_answer_at_an_exit_waits_for_a_slow_disk() {
    let s = shared();
    let mut w = opened(&s, 1, "tok");
    w.tabs[0].doc.borrow_mut().insert("first");
    w.keep_now();
    kept(&s);
    // A disk that answers after a while, as a pipe no one writes to does.
    let d = keep::dir().unwrap();
    w.tabs[0].doc.borrow_mut().insert(" more");
    let pipe = d.join(keep::name_for(&d, "first more").0);
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let answers = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(2600));
        drop(std::fs::OpenOptions::new().write(true).open(&pipe).unwrap());
    });
    let start = std::time::Instant::now();
    w.session_ending();
    assert!(!w.close_asked(&mut Window::default()));
    answer(&mut w, Answer::Discard);
    assert!(start.elapsed().as_millis() < 1500, "nothing waits before the questions are answered");
    w.closed();
    let texts = keep::load().windows.iter().flat_map(|w| &w.tabs).filter(|t| t.text.is_some()).count();
    assert_eq!(texts, 0, "what was thrown away does not come back");
    answers.join().unwrap();
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn with_no_room_at_all_an_answer_is_kept_all_the_same() {
    let dir = std::env::temp_dir().join(format!("vergence-edit-noroom-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let paths = ["dropped.txt", "saved.txt", "open.txt", "twin.txt"].map(|n| dir.join(n));
    paths.iter().for_each(|p| std::fs::write(p, "old\n").unwrap());
    let s = shared();
    let mut w = opened(&s, 1, "tok");
    w.open_files(&paths);
    for (i, words) in ["one ", "two ", "three ", "one "].iter().enumerate() {
        w.tabs[i].doc.borrow_mut().insert(words);
    }
    w.keep_now();
    assert_eq!(kept(&s)[0].tabs.iter().filter(|t| t.text.is_some()).count(), 4);
    // The list cannot be replaced: another is in its place for the while.
    let d = keep::dir().unwrap();
    let list = std::fs::read(d.join("session")).unwrap();
    std::fs::remove_file(d.join("session")).unwrap();
    std::fs::create_dir(d.join("session")).unwrap();
    std::fs::write(d.join("session/x"), "").unwrap();
    let win = &mut Window::default();
    w.close_tab(w.tabs[0].id, win);
    answer(&mut w, Answer::Discard);
    assert!(w.save(w.tabs[0].id));
    s.borrow().keeper.wait(std::time::Duration::from_secs(20));
    std::fs::remove_dir_all(d.join("session")).unwrap();
    std::fs::write(d.join("session"), list).unwrap();
    let now = keep::load().windows;
    let texts: Vec<Option<&str>> = now[0].tabs.iter().map(|t| t.text.as_deref()).collect();
    // The thrown away one's text is another document's too: that one's stays.
    assert_eq!(texts, [Some("one old\n"), None, Some("three old\n"), Some("one old\n")]);
    // That one answered for as well: it goes.
    std::fs::remove_file(d.join("session")).unwrap();
    std::fs::create_dir(d.join("session")).unwrap();
    w.close_tab(w.tabs[2].id, win);
    answer(&mut w, Answer::Discard);
    w.keep_now();
    s.borrow().keeper.wait(std::time::Duration::from_secs(20));
    let left = std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.path().is_file());
    let left: Vec<String> = left.map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
    assert_eq!(left, ["three old\n"], "the open one's text alone");
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_tab_s_answer_is_kept_at_once() {
    let s = shared();
    let mut w = opened(&s, 1, "tok");
    let t = w.untitled_tab();
    w.tabs.push(t);
    w.tabs[0].doc.borrow_mut().insert("unsaved");
    w.keep_now();
    assert_eq!(unsaved_kept(&s), 1);
    w.close_tab(w.tabs[0].id, &mut Window::default());
    answer(&mut w, Answer::Discard);
    assert_eq!(unsaved_kept(&s), 0);
    std::fs::remove_dir_all(keep::dir().unwrap()).unwrap();
}

#[test]
fn a_start_clears_what_a_write_cut_short_left() {
    let d = keep::dir().unwrap();
    std::fs::create_dir_all(&d).unwrap();
    let gone = u32::MAX;
    let parts = [format!("session.{gone}.0.part"), format!("text-1-0.{gone}.4.part")];
    parts.iter().for_each(|p| std::fs::write(d.join(p), "half").unwrap());
    assert!(keep::load().unread.is_empty(), "never whole: nothing to say");
    assert!(parts.iter().all(|p| !d.join(p).exists()));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_text_no_list_names_is_put_aside_and_said() {
    let d = keep::dir().unwrap();
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("text-1-0"), "whole").unwrap();
    let words = session::unread_words(&keep::load().unread).expect("said");
    assert!(words.starts_with("Unsaved work from last time could not be brought back."), "{words}");
    assert!(words.ends_with("/unread-1-text-1-0"), "{words}");
    assert_eq!(std::fs::read_to_string(d.join("unread-1-text-1-0")).unwrap(), "whole");
    std::fs::remove_dir_all(&d).unwrap();
}
