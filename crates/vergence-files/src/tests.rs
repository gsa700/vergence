//! FileView's window's tests (main.rs's `mod tests`).

use super::*;
use crate::drives::{df_free, parse_df_free};
use crate::tab::as_trashed;
use std::path::Path;

fn shared() -> SharedRef {
    lone_shared()
}

#[test]
fn the_trash_lists_names_they_had_and_where_from() {
    let d = std::env::temp_dir().join(format!("vergence-files-trash-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let (files_dir, info) = (d.join("files"), d.join("info"));
    std::fs::create_dir_all(&files_dir).unwrap();
    std::fs::create_dir_all(&info).unwrap();
    // Two notes.txt thrown away: the second has a name of its own in the Trash.
    std::fs::write(files_dir.join("notes.txt"), "one").unwrap();
    std::fs::write(files_dir.join("notes 2.txt"), "two").unwrap();
    std::fs::write(
        info.join("notes.txt.trashinfo"),
        "[Trash Info]\nPath=/home/u/Documents/notes.txt\nDeletionDate=2026-11-17T10:00:00\n",
    )
    .unwrap();
    std::fs::write(
        info.join("notes 2.txt.trashinfo"),
        "[Trash Info]\nPath=/home/u/src/notes.txt\nDeletionDate=2026-11-18T10:00:00\n",
    )
    .unwrap();
    // One with no info (put there by hand) keeps its own name.
    std::fs::write(files_dir.join("stray"), "").unwrap();
    let mut v = files::read_folder(&files_dir).unwrap();
    let from = as_trashed(&mut v, &d);
    let by = |p: &str| v.iter().find(|e| e.path == files_dir.join(p)).unwrap();
    assert_eq!(by("notes.txt").name, "notes.txt");
    assert_eq!(by("notes 2.txt").name, "notes.txt", "shown by the name it had");
    assert_eq!(
        from.get(&files_dir.join("notes 2.txt")).map(PathBuf::as_path),
        Some(Path::new("/home/u/src/notes.txt"))
    );
    assert_eq!(
        by("notes 2.txt").changed,
        std::fs::metadata(info.join("notes 2.txt.trashinfo")).and_then(|m| m.modified()).ok(),
        "deleted when its info was written"
    );
    assert_eq!(by("stray").name, "stray");
    assert!(!from.contains_key(&files_dir.join("stray")));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_tab_goes_back_forward_and_up() {
    let dir = std::env::temp_dir().join(format!("vergence-files-{}", std::process::id()));
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(dir.join("a.txt"), "x").unwrap();
    let mut v = Viewer::new(shared());
    v.open_paths(std::slice::from_ref(&dir));
    assert_eq!(v.visible().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["sub", "a.txt"], "folders first");
    v.go(Showing::Folder(sub.clone()));
    v.up();
    let t = v.front_tab().unwrap();
    assert_eq!(t.showing, Showing::Folder(dir.clone()));
    assert_eq!(t.chosen, vec![sub.clone()], "the folder come up from is chosen");
    v.back();
    assert_eq!(v.front_tab().unwrap().showing, Showing::Folder(sub.clone()));
    v.forward();
    assert_eq!(v.front_tab().unwrap().showing, Showing::Folder(dir.clone()));
    // A file given opens its folder with it chosen.
    let mut v = Viewer::new(shared());
    v.open_paths(&[dir.join("a.txt")]);
    assert_eq!(v.front_tab().unwrap().chosen, vec![dir.join("a.txt")]);
    // Files milestone 3: more folders handed over open in tabs of this
    // window, the newest in front; nothing given, a window of its own.
    v.open_paths(std::slice::from_ref(&sub));
    assert_eq!(v.tabs.len(), 2);
    assert_eq!(v.front_tab().unwrap().showing, Showing::Folder(sub.clone()));
    assert!(v.pending.is_empty());
    v.open_paths(&[]);
    assert_eq!((v.tabs.len(), v.pending.len()), (2, 1));
    v.narrow = "zzz".into();
    assert!(v.visible().is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn free_space_is_read_from_df() {
    let text = "Filesystem     1024-blocks      Used Available Capacity Mounted on\n/dev/nvme0n1p2   479596204 201234567 254000000      45% /\n";
    assert_eq!(parse_df_free(text), Some(254_000_000 * 1024));
    assert_eq!(parse_df_free("only a heading\n"), None);
    // The real thing, on whatever system this is.
    assert!(df_free(&std::env::temp_dir()).is_some_and(|n| n > 0));
}

/// Back and Forward bring each folder back where it was scrolled; a
/// folder new to the tab starts at its top.
#[test]
fn folders_come_back_at_their_scroll_places() {
    let dir = std::env::temp_dir().join(format!("vergence-files-places-{}", std::process::id()));
    let (a, b) = (dir.join("a"), dir.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let mut v = Viewer::new(shared());
    v.open_paths(std::slice::from_ref(&a));
    v.front_mut().unwrap().scroll = 300.0;
    v.go(Showing::Folder(b.clone()));
    assert_eq!(v.front_mut().unwrap().want.take(), Some(0.0), "a new folder: the top");
    v.front_mut().unwrap().scroll = 75.0;
    v.back();
    assert_eq!(v.front_mut().unwrap().want.take(), Some(300.0));
    v.forward();
    assert_eq!(v.front_mut().unwrap().want.take(), Some(75.0));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Rename in place (step 5): the one chosen item clicked again, then a
/// pause, makes its name a field; a double click opens it instead.
#[test]
fn a_second_click_and_a_pause_renames_a_double_click_opens() {
    let dir = std::env::temp_dir().join(format!("vergence-files-ren-{}", std::process::id()));
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let mut v = Viewer::new(shared());
    v.open_paths(std::slice::from_ref(&dir));
    let mut w = Window::default();
    // A double click on the chosen folder: it opens, nothing is renamed.
    v.update(Msg::Click(0), &mut w);
    std::thread::sleep(v.double_gap() + std::time::Duration::from_millis(50));
    v.update(Msg::Click(0), &mut w);
    // Close together, however busy the machine is.
    v.last_click.as_mut().unwrap().0 = std::time::Instant::now() + std::time::Duration::from_secs(60);
    v.update(Msg::Click(0), &mut w);
    assert_eq!(v.front_tab().unwrap().showing, Showing::Folder(sub.clone()), "opened");
    assert!(v.rename_after.is_none());
    std::thread::sleep(v.double_gap() + std::time::Duration::from_millis(80));
    assert!(!v.timer(RENAME_TIMER, &mut w) && v.naming.is_none(), "no rename after a double click");
    // Back up: a click, a pause, a click, a pause: its name a field in its row.
    v.back();
    v.update(Msg::Click(0), &mut w);
    std::thread::sleep(v.double_gap() + std::time::Duration::from_millis(50));
    v.update(Msg::Click(0), &mut w);
    std::thread::sleep(v.double_gap() + std::time::Duration::from_millis(80));
    assert!(v.timer(RENAME_TIMER, &mut w));
    assert_eq!(v.renaming_row(), Some(0));
    // A click on another place keeps the name typed.
    v.update(Msg::NameTyped("renamed".into()), &mut w);
    v.update(Msg::Run(cmd::RELOAD), &mut w);
    assert!(dir.join("renamed").is_dir() && v.naming.is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Tabs: each keeps its folder and choice; the next and previous go
/// round; a tab taken out leaves the next one in front, and a tab from
/// another window takes this window's folder sizes.
#[test]
fn tabs_keep_their_own_folders() {
    let dir = std::env::temp_dir().join(format!("vergence-files-tabs-{}", std::process::id()));
    let (a, b) = (dir.join("a"), dir.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let mut v = Viewer::new(shared());
    v.open_paths(&[a.clone(), b.clone()]);
    let ids: Vec<u32> = v.tabs.iter().map(|t| t.id).collect();
    assert_eq!(v.front, ids[1], "the last handed over in front");
    v.narrow = "x".into();
    v.front = ids[0];
    v.tab_changed();
    assert!(v.narrow.is_empty(), "the narrowing is the window's: it starts again");
    assert_eq!(v.front_tab().unwrap().showing, Showing::Folder(a.clone()));
    let t = v.remove_tab(ids[0]).unwrap();
    assert_eq!(v.front, ids[1]);
    let mut other = Viewer::new(shared());
    other.take_tab(t, 0);
    assert!(Arc::ptr_eq(&other.tabs[0].sizes, &other.sizes));
    assert_eq!(other.front_tab().unwrap().showing, Showing::Folder(a.clone()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_folder_read_again_keeps_its_counted_size() {
    let dir = std::env::temp_dir().join(format!("vergence-files-s-{}", std::process::id()));
    let (big, small) = (dir.join("big"), dir.join("small"));
    std::fs::create_dir_all(&big).unwrap();
    std::fs::create_dir_all(&small).unwrap();
    let mut v = Viewer::new(shared());
    v.open_paths(std::slice::from_ref(&dir));
    let when = |p: &Path| std::fs::metadata(p).unwrap().modified().ok();
    v.sizes.lock().unwrap().insert(big.clone(), (when(&big), Some(9_000)));
    v.sizes.lock().unwrap().insert(small.clone(), (when(&small), Some(10)));
    v.sort = (files::SortBy::Size, false);
    let names = |v: &Viewer| v.visible().iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    assert!(v.front_mut().unwrap().put_sizes(), "counted sizes go into the entries");
    assert_eq!(names(&v), vec!["big", "small"], "largest first");
    // Read again (a change in the folder): the sizes are there at once.
    v.front_mut().unwrap().read();
    assert_eq!(names(&v), vec!["big", "small"]);
    assert!(!v.front_mut().unwrap().put_sizes(), "nothing more to put");
    // A folder changed since it was counted is not given the old size.
    std::fs::write(small.join("x"), "x").unwrap();
    v.front_mut().unwrap().read();
    let e = v.front_tab().unwrap().entries.iter().find(|e| e.name == "small").unwrap().size;
    assert_ne!(e, 10);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_arrows_and_clicks_choose() {
    let dir = std::env::temp_dir().join(format!("vergence-files-c-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for n in ["1.txt", "2.txt", "3.txt"] {
        std::fs::write(dir.join(n), "x").unwrap();
    }
    let mut v = Viewer::new(shared());
    v.open_paths(std::slice::from_ref(&dir));
    v.move_cursor(1);
    v.move_cursor(1);
    assert_eq!(v.front_tab().unwrap().chosen, vec![dir.join("2.txt")]);
    v.mods.shift = true;
    v.click(2);
    assert_eq!(v.front_tab().unwrap().chosen.len(), 2, "Shift+click: a run");
    v.mods = Modifiers { ctrl: true, ..Modifiers::default() };
    v.click(0);
    assert_eq!(v.front_tab().unwrap().chosen.len(), 3, "Ctrl+click adds");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_drop_on_a_sidebar_place_goes_into_it_and_between_rows_is_a_shortcut() {
    use crate::sidebar::{Drop, HEAD_H, Item, Line, PAD, ROW_H, Section, drop_at};
    let item = |name: &str, path: &str, file: bool| Item {
        name: name.into(),
        path: Some(PathBuf::from(path)),
        file,
        place: None,
    };
    let lines = vec![
        Line::Head(Section::Favorites),
        Line::Item(Section::Favorites, item("Home", "/home/dave", false)),
        Line::Item(Section::Favorites, item("Downloads", "/home/dave/Downloads", false)),
        Line::Item(Section::Favorites, item("notes.txt", "/home/dave/notes.txt", true)),
        Line::Head(Section::Locations),
        Line::Item(Section::Locations, item("Trash", "/home/dave/.local/share/Trash/files", false)),
    ];
    let row = |i: usize, share: f32| {
        let top: f32 =
            PAD + lines[..i].iter().map(|l| if matches!(l, Line::Head(_)) { HEAD_H } else { ROW_H }).sum::<f32>();
        let h = if matches!(lines[i], Line::Head(_)) { HEAD_H } else { ROW_H };
        top + h * share
    };
    // The middle of "Downloads": into it (it used to make a shortcut).
    assert_eq!(drop_at(&lines, row(2, 0.5)), Drop::Into(2));
    // Its top and bottom quarters: a shortcut before it, or after it.
    assert_eq!(drop_at(&lines, row(2, 0.1)), Drop::Between(1));
    assert_eq!(drop_at(&lines, row(2, 0.9)), Drop::Between(2));
    // The heading: first; a file's row: before or after it, never into it.
    assert_eq!(drop_at(&lines, row(0, 0.5)), Drop::Between(0));
    assert_eq!(drop_at(&lines, row(3, 0.4)), Drop::Between(2));
    // A place under Locations: into it wherever on its row.
    assert_eq!(drop_at(&lines, row(5, 0.1)), Drop::Into(5));
    assert_eq!(drop_at(&lines, row(5, 0.9)), Drop::Into(5));
    assert_eq!(drop_at(&lines, 10_000.0), Drop::Nothing);
}

#[test]
fn a_drop_that_would_do_nothing_or_harm_is_refused_before_it_lands() {
    use crate::dnd::pointless;
    let p = |s: &str| PathBuf::from(s);
    let picked = [p("/m/Pictures/a.jpg"), p("/m/Pictures/b.jpg")];
    // Into the folder they are in: nothing would happen.
    assert!(pointless(&picked, Path::new("/m/Pictures")));
    // Into a folder beside them: a move.
    assert!(!pointless(&picked, Path::new("/m/Pictures/Old")));
    // A folder onto itself, or into a folder inside it.
    let folder = [p("/m/Pictures")];
    assert!(pointless(&folder, Path::new("/m/Pictures")));
    assert!(pointless(&folder, Path::new("/m/Pictures/Old")));
    assert!(!pointless(&folder, Path::new("/m/Downloads")));
    // A drag from elsewhere, not known before it lands: not refused.
    assert!(!pointless(&[], Path::new("/m/Pictures")));
}

/// Perception milestone 1: an icon view's thumbnails, those on screen first.
#[test]
fn thumbnails_on_screen_come_first_then_the_nearest() {
    use crate::view::thumb_order;
    // 40 entries, 4 to a row (10 rows of 100 points: content 1000), all pictures.
    let all: Vec<usize> = (0..40).collect();
    // At the top before any layout: in their order.
    assert_eq!(thumb_order(&all, 40, 4, None), all);
    // Scrolled to rows 5-6 (offset 500, 200 showing): those 8 first, left to
    // right; then row 7 (below) before row 4 (above); then 8 before 3...
    let o = thumb_order(&all, 40, 4, Some((500.0, 1000.0, 200.0)));
    assert_eq!(&o[..8], &[20, 21, 22, 23, 24, 25, 26, 27]);
    assert_eq!(&o[8..16], &[28, 29, 30, 31, 16, 17, 18, 19]);
    assert_eq!(&o[16..24], &[32, 33, 34, 35, 12, 13, 14, 15]);
    assert_eq!(o.len(), 40);
    // Only the pictures are asked for: a folder's places are skipped, and the
    // rows still count every entry.
    let pics: Vec<usize> = (0..40).filter(|i| i % 3 != 0).collect();
    let o = thumb_order(&pics, 40, 4, Some((500.0, 1000.0, 200.0)));
    assert_eq!(&o[..5], &[20, 22, 23, 25, 26]);
    assert!(!o.contains(&21) && o.len() == pics.len());
    // At the very end, and a view taller than its content: nothing lost.
    let o = thumb_order(&all, 40, 4, Some((800.0, 1000.0, 200.0)));
    assert_eq!(&o[..8], &[32, 33, 34, 35, 36, 37, 38, 39]);
    let o = thumb_order(&all, 40, 4, Some((0.0, 1000.0, 5000.0)));
    assert_eq!(o, all);
    // Odd input does not panic: no row, a zero span, one entry.
    assert_eq!(thumb_order(&[], 0, 0, Some((0.0, 0.0, 0.0))), Vec::<usize>::new());
    assert_eq!(thumb_order(&[0], 1, 4, Some((10.0, 0.0, 100.0))), [0]);
}

/// Up and Down in the icon view move by the icons a row holds, from the
/// folder's own width (a 160 pt sidebar was assumed: 8 to a row where 6 fit).
#[test]
fn icons_to_a_row_from_the_folder_s_width() {
    use crate::keys::icons_per_row;
    // 6 cells (6 x 100 + 5 x 6 = 630) and the padding (12) fit 642.
    assert_eq!(icons_per_row(642.0), 6);
    assert_eq!(icons_per_row(641.0), 5);
    assert_eq!(icons_per_row(748.0), 7);
    // Never none, however narrow.
    assert_eq!(icons_per_row(50.0), 1);
    assert_eq!(icons_per_row(0.0), 1);
}

/// A job of the window's, waited for.
fn job_done(v: &mut Viewer) {
    for _ in 0..1000 {
        v.job_ended();
        if v.jobs().next().is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the job did not end");
}

#[test]
fn trash_and_undo_across_disks_are_work_the_window_does_not_wait_for() {
    use crate::ops::tests::{other_disk, own_trash, tmp};
    let (d, Some(o)) = (tmp("far-job"), other_disk("far-job")) else { return };
    let _own = own_trash(&d);
    let (near, far) = (d.join("near"), o.join("far"));
    std::fs::write(&near, "near").unwrap();
    std::fs::write(&far, "far").unwrap();
    let mut v = Viewer::new(shared());
    v.open_paths(std::slice::from_ref(&d));
    let mut w = Window::default();
    // On the Trash's own disk it is there at once.
    v.trash_these(std::slice::from_ref(&near));
    assert!(v.job.is_none() && !near.exists());
    v.run(cmd::UNDO, &mut w);
    assert!(v.job.is_none() && near.exists());
    // From another, both in one: a job, and one undo for the two.
    v.trash_these(&[near.clone(), far.clone()]);
    assert!(v.job.is_some(), "copied by a worker");
    job_done(&mut v);
    assert_eq!((v.notice.clone(), near.exists(), far.exists()), (None, false, false));
    v.run(cmd::UNDO, &mut w);
    assert!(v.job.is_some(), "and back by one");
    job_done(&mut v);
    assert_eq!(v.notice, None);
    assert_eq!(std::fs::read_to_string(&far).unwrap(), "far");
    assert!(near.exists() && ops::trashed().is_empty());
    std::fs::remove_dir_all(&d).unwrap();
    std::fs::remove_dir_all(&o).unwrap();
}

#[test]
fn the_trash_shows_what_lies_on_the_drives_plugged_in() {
    use crate::ops::tests::{own_trash, tmp};
    let d = tmp("trash-drives");
    let _own = own_trash(&d);
    let stick = d.join("STICK");
    std::fs::create_dir_all(&stick).unwrap();
    *ops::PLUGGED.lock().unwrap() = vec![stick.clone()];
    let (near, far, stuck) = (d.join("near"), stick.join("far"), stick.join("stuck"));
    for f in [&near, &far, &stuck] {
        std::fs::write(f, "x").unwrap();
    }
    let mut v = Viewer::new(shared());
    v.trash_these(&[near.clone(), far.clone()]);
    assert!(v.job.is_none(), "each by a rename");
    let mut t = Viewer::trash_window(shared()).unwrap();
    let mut names: Vec<String> = t.front_tab().unwrap().entries.iter().map(|e| e.name.clone()).collect();
    names.sort();
    assert_eq!(names, ["far", "near"]);
    let at = t.front_tab().unwrap().entries.iter().find(|e| e.name == "far").unwrap().path.clone();
    assert_eq!(t.front_tab().unwrap().from.get(&at), Some(&far));
    t.front_mut().unwrap().chosen = vec![at];
    t.run(cmd::RESTORE, &mut Window::default());
    assert!(far.exists() && !near.exists() && t.front_tab().unwrap().entries.len() == 1);
    // Nothing goes into its trash: asked, and all else goes on.
    std::fs::write(&near, "x").unwrap();
    std::fs::remove_dir_all(vergence_media::trash::place(&stick)).unwrap();
    std::fs::write(vergence_media::trash::place(&stick), "").unwrap();
    v.trash_these(&[stuck.clone(), near.clone()]);
    assert!(stuck.exists() && !near.exists() && v.notice.is_none());
    let why = "the drive “STICK” cannot hold a Trash".to_string();
    assert_eq!(v.ask, Some(Ask::NoTrash(vec![stuck], why)));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_window_with_work_going_on_asks_before_it_closes() {
    let dir = std::env::temp_dir().join(format!("vergence-files-close-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut v = Viewer::new(shared());
    v.open_paths(std::slice::from_ref(&dir));
    let mut w = Window::default();
    assert!(v.close_asked(&mut w), "nothing going on: it closes");
    let going = |v: &mut Viewer| {
        v.start_job("Copying 1 item".into(), report::About::words("1 item"), |p| {
            while !p.stop.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            (ops::Done::nothing(), Some("Stopped.".into()))
        })
    };
    going(&mut v);
    assert!(!v.close_asked(&mut w), "the copy would end with the window");
    let stopped = |v: &Viewer| v.job.as_ref().unwrap().progress.stop.load(std::sync::atomic::Ordering::Relaxed);
    assert!(!stopped(&v), "asked, not stopped");
    // Its last tab closed is the window closed.
    let tab = v.front;
    v.close_tab(tab, &mut w);
    assert_eq!(v.tabs.len(), 1);
    // Told to stop, it is given a while to clean up, then not waited for.
    v.closing.say_go();
    v.close_when_stopped(&mut w);
    assert!(stopped(&v));
    assert!(!v.close_asked(&mut w), "a second close waits for the job");
    v.closing.long_ago();
    assert!(v.close_asked(&mut w), "but not for ever");
    job_done(&mut v);
    v.close_when_stopped(&mut w);
    going(&mut v);
    assert!(!v.close_asked(&mut w), "the next job is asked about again");
    v.job.as_ref().unwrap().progress.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    job_done(&mut v);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn work_in_the_sessions_list_goes_on_beside_the_next_and_without_the_window() {
    let mut v = Viewer::new(shared());
    let mut w = Window::default();
    let going = |v: &mut Viewer, words: &str| {
        v.start_job(words.into(), report::About::words(words), |p| {
            while !p.stop.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            (ops::Done::nothing(), Some("Stopped.".into()))
        })
    };
    let set = |v: &Viewer, i: usize, of: fn(&ops::Progress) -> &std::sync::atomic::AtomicBool| {
        of(&v.jobs().nth(i).unwrap().progress).store(true, std::sync::atomic::Ordering::Relaxed)
    };
    going(&mut v, "one");
    assert!(v.occupied() && !v.close_asked(&mut w), "in no list, it is this window's");
    v.closing = Default::default();
    set(&v, 0, |p| &p.listed);
    assert!(!v.occupied() && v.close_asked(&mut w), "in the list, it needs no window");
    going(&mut v, "two");
    assert_eq!(v.jobs().map(|j| j.words.as_str()).collect::<Vec<_>>(), ["one", "two"]);
    assert!(v.occupied(), "the second is in no list yet");
    // The first over, the second goes on.
    set(&v, 0, |p| &p.stop);
    while v.jobs().count() == 2 {
        std::thread::sleep(std::time::Duration::from_millis(1));
        v.job_ended();
    }
    assert_eq!(v.jobs().map(|j| j.words.as_str()).collect::<Vec<_>>(), ["two"]);
    set(&v, 0, |p| &p.stop);
    job_done(&mut v);
}

#[test]
fn a_drive_stays_in_the_sidebar_until_it_can_be_pulled_out() {
    let mut v = Viewer::new(shared());
    let stick = PathBuf::from("/run/media/nobody/STICK");
    let there = |v: &Viewer| v.side_lines().iter().any(|l| matches!(l, sidebar::Line::Item(_, i) if i.name == "STICK"));
    assert!(!there(&v));
    v.eject(stick.clone(), "STICK".into());
    assert!(v.finishing(&stick) && there(&v), "in no list, and still being written");
    for _ in 0..1000 {
        if v.ejects_answered() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!v.finishing(&stick) && !there(&v));
}

/// The desktop's own window is never asked to close, so the progress window
/// speaks for its work: at a logout too.
#[test]
fn the_progress_window_asks_before_it_closes() {
    let p = Arc::new(ops::Progress::default());
    let mut g = going::Going::new("vergence-desktop", "Copying 1 item", p.clone());
    let mut w = Window::default();
    assert!(!g.close_asked(&mut w), "the copy goes on");
    assert!(!p.stop.load(std::sync::atomic::Ordering::Relaxed));
    // Put away, it goes on, and is asked about again.
    g.closing.say(vergence_widgets::ask::Said::Other(1));
    g.woken(&mut w);
    assert!(!p.stop.load(std::sync::atomic::Ordering::Relaxed), "hidden, the copy goes on");
    assert!(!g.close_asked(&mut w), "and the next close asks");
    g.closing.say_go();
    g.woken(&mut w);
    assert!(p.stop.load(std::sync::atomic::Ordering::Relaxed), "Stop and Close stops it");
    assert!(!g.close_asked(&mut w), "and waits for it");
    going::tell(&g.shown(), true);
    assert!(g.close_asked(&mut w), "over, it closes");
}

#[test]
fn a_paste_is_of_the_files_only_while_the_clipboard_is_still_theirs() {
    use crate::ops::tests::tmp;
    let d = tmp("paste-since");
    let to = d.join("to");
    std::fs::create_dir(&to).unwrap();
    let file = d.join("one");
    std::fs::write(&file, "one").unwrap();
    let mut v = Viewer::new(shared());
    v.open_paths(std::slice::from_ref(&to));
    let mut w = Window::default();
    let kinds = |k: &[&str]| k.iter().map(|k| k.to_string()).collect::<Vec<_>>();
    // The paste asked for, and `text` the answer.
    let answer = |v: &mut Viewer, text: &str| {
        *v.pasting.as_ref().expect("the text is asked for").text.lock().unwrap() = Some(text.into());
        let found = v.pasted();
        assert!(v.pasting.is_none());
        found
    };
    clip::set(Some((vec![file.clone()], true)));
    v.clipboard(&kinds(&["text/plain", "x-vergence-copy/1"]));
    v.run(cmd::PASTE, &mut w);
    assert!(v.job.is_none(), "not before the text is seen");
    assert_eq!(
        answer(&mut v, &clip::text(std::slice::from_ref(&file))),
        Some(((vec![file.clone()], true), to.clone()))
    );
    // Something else was copied since: a word, and the files stay.
    v.run(cmd::PASTE, &mut w);
    assert_eq!(answer(&mut v, "a line of a letter"), None);
    assert!(v.notice.take().is_some() && file.exists());
    // A picture: there is no text to ask for.
    v.clipboard(&kinds(&["image/png", "x-vergence-copy/2"]));
    v.run(cmd::PASTE, &mut w);
    assert!(v.pasting.is_none() && v.job.is_none() && v.notice.take().is_some());
    // Nothing on it: they are the last copied.
    v.clipboard(&[]);
    v.run(cmd::PASTE, &mut w);
    assert!(v.job.is_some());
    job_done(&mut v);
    assert!(to.join("one").exists() && !file.exists(), "moved");
    clip::set(None);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn files_copied_elsewhere_are_listed_asked_about_and_made_here() {
    use crate::ops::tests::tmp;
    use vergence_protocol::window::{COPY_ELSEWHERE, COPY_FILES, COPY_FILES_LIST};
    let d = tmp("from-far");
    let (there, here) = (d.join("there"), d.join("here"));
    std::fs::create_dir_all(there.join("tree/in")).unwrap();
    std::fs::create_dir(&here).unwrap();
    std::fs::write(there.join("tree/in/a"), vec![7; 3 << 20]).unwrap();
    std::fs::write(there.join("one"), "new").unwrap();
    std::fs::write(here.join("one"), "old").unwrap();
    let items = [there.join("tree"), there.join("one")];
    // (clip::get's is this thread's own in a test: written here as give does.)
    let far = |kind: &str| {
        let (read, write) = vergence_protocol::sock::pipe().unwrap();
        let (items, list) = (items.clone(), kind == COPY_FILES_LIST);
        std::thread::spawn(move || {
            let mut w = std::fs::File::from(write);
            let never = std::sync::atomic::AtomicBool::new(false);
            if list { far::write_list(&items, &mut w) } else { vergence_archive::send::send(&items, &mut w, &never) }
        });
        Some(read)
    };
    let mut w = Window::default();
    let mut v = Viewer::new(shared());
    v.open_paths(std::slice::from_ref(&here));
    // An older end offers no files.
    let offers = |v: &mut Viewer| {
        use vergence_ui::MenuLine;
        let paste = |l: &MenuLine| matches!(l, MenuLine::Item { id, .. } if *id == cmd::PASTE);
        v.ground_menu().iter().any(paste)
    };
    v.clipboard(&["text/plain".into(), COPY_ELSEWHERE.into()]);
    assert!(!offers(&mut v));
    v.run(cmd::PASTE, &mut w);
    assert!(v.far.is_none() && v.notice.take().is_some());
    let mut kinds = far::kinds(true);
    kinds.extend(["text/plain".into(), COPY_ELSEWHERE.into()]);
    v.clipboard(&kinds);
    assert!(offers(&mut v), "the menu has Paste, as the keys do");
    let paste = |v: &mut Viewer, w: &mut Window| {
        v.run(cmd::PASTE, w);
        v.clipboard_comes(COPY_FILES_LIST, far(COPY_FILES_LIST));
        for _ in 0..500 {
            if v.far_goes_on(w) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("no list came");
    };
    paste(&mut v, &mut w);
    assert!(matches!(&v.ask, Some(Ask::ClashFar { names, .. }) if names == &["one"]), "asked before anything comes");
    v.update(Msg::Answer(Some(ops::Clash::KeepBoth)), &mut w);
    assert!(v.clipboard_comes(COPY_FILES, far(COPY_FILES)));
    job_done(&mut v);
    assert_eq!(std::fs::read(here.join("tree/in/a")).unwrap().len(), 3 << 20);
    assert_eq!(std::fs::read_to_string(here.join("one 2")).unwrap(), "new");
    assert_eq!(std::fs::read_to_string(here.join("one")).unwrap(), "old");
    assert!(v.notice.take().is_some_and(|n| n.contains("originals")), "a cut says that it was a copy");
    assert_eq!(std::fs::read_dir(&here).unwrap().count(), 3, "nothing hidden stays");
    // Hidden items are asked about before anything else, and left out if so said.
    let _ = std::fs::write(there.join(".profile"), "run me");
    let items = [there.join(".profile"), there.join("one")];
    let list = || {
        let (read, write) = vergence_protocol::sock::pipe().unwrap();
        far::write_list(&items, &mut std::fs::File::from(write)).unwrap();
        Some(read)
    };
    for too in [false, true] {
        v.run(cmd::PASTE, &mut w);
        v.clipboard_comes(COPY_FILES_LIST, list());
        while !v.far_goes_on(&mut w) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(matches!(&v.ask, Some(Ask::HiddenFar { names, .. }) if names == &[".profile"]));
        v.update(Msg::Hidden(too), &mut w);
        // Then the names taken here, of what is still to come.
        assert!(
            matches!(&v.ask, Some(Ask::ClashFar { list, names, .. }) if names == &["one"] && list.len() == 1 + too as usize)
        );
        v.update(Msg::Answer(None), &mut w);
        assert!(v.far.is_none());
    }
    assert!(!here.join(".profile").exists());
    // Not to be had any more, or an end that only closes: a word, and no more.
    v.run(cmd::PASTE, &mut w);
    v.clipboard_comes(COPY_FILES_LIST, None);
    assert!(v.far.is_none() && v.notice.take().is_some());
    std::fs::remove_dir_all(&d).unwrap();
}
