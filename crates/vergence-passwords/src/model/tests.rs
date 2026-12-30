use super::*;
use std::io::Read;

struct Bench {
    m: Model,
    service: UnixStream,
    counter: u64,
}

fn entry(n: u8, kind: u16, name: &str) -> Entry {
    Entry { id: [n; 16], kind, name: name.into(), changed: 7, has_password: true, ..Entry::default() }
}

impl Bench {
    fn new() -> Bench {
        let (ours, service) = UnixStream::pair().unwrap();
        service.set_nonblocking(true).unwrap();
        let mut m = Model::new();
        m.news(News::Up(ours));
        m.news(News::Said(0, FromService::Hello(window::VERSION)));
        Bench { m, service, counter: 1 }
    }

    fn open(entries: &[Entry]) -> Bench {
        let mut b = Bench::new();
        b.state(State::Open);
        b.list(entries);
        assert_eq!(b.m.page(), Page::List);
        b
    }

    fn state(&mut self, state: State) {
        self.m.news(News::Said(0, FromService::State { state, read_only: false, older: false }));
    }

    /// What the window has asked, all of it.
    fn heard(&mut self) -> Vec<(u32, ToService)> {
        let mut all = Vec::new();
        let _ = self.service.read_to_end(&mut all);
        let mut rest = &all[..];
        let mut said = Vec::new();
        while !rest.is_empty() {
            let len = u32::from_le_bytes(rest[1..5].try_into().unwrap()) as usize;
            said.push(ToService::parse(&rest[5..5 + len]).unwrap());
            rest = &rest[5 + len..];
        }
        said
    }

    fn one(&mut self) -> (u32, ToService) {
        let mut all = self.heard();
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    /// Answers one request for the list with all of it.
    fn list(&mut self, entries: &[Entry]) {
        let (n, ToService::List(0)) = self.one() else { panic!() };
        self.page(n, 0, entries.len(), entries);
    }

    fn page(&mut self, n: u32, from: u32, of: usize, entries: &[Entry]) {
        let page = FromService::Page {
            counter: self.counter,
            from,
            of: of as u32,
            backed_up: (7, 2),
            entries: entries.to_vec(),
        };
        self.m.news(News::Said(n, page));
    }

    fn says(&mut self, n: u32, m: FromService) {
        self.m.news(News::Said(n, m));
    }
}

fn secret(password: &str, note: &str) -> FromService {
    FromService::Secret { password: Wiping(password.into()), note: Wiping(note.into()) }
}

fn two() -> Vec<Entry> {
    vec![Entry { has_note: true, ..entry(1, kind::WEB, "shop") }, entry(2, kind::MACHINE, "Office")]
}

#[test]
fn a_list_in_pages_that_changes_on_the_way() {
    let mut b = Bench::new();
    b.state(State::Open);
    let all = [entry(1, kind::NOTE, "b"), entry(2, kind::WEB, "B"), entry(3, kind::WEB, "a")];
    let (n, ToService::List(0)) = b.one() else { panic!() };
    b.page(n, 0, 3, &all[..1]);
    let (n, ToService::List(1)) = b.one() else { panic!() };
    // It changed: begun again, and an answer to the first is not taken.
    b.counter = 2;
    b.page(n, 1, 3, &all[1..2]);
    let (again, ToService::List(0)) = b.one() else { panic!() };
    b.page(n, 0, 3, &all);
    assert!(b.m.list.is_empty());
    b.page(again, 0, 3, &all[..2]);
    let (n, ToService::List(2)) = b.one() else { panic!() };
    b.page(n, 2, 3, &all[2..]);
    let names: Vec<_> = b.m.sorted().map(|(g, l)| (g, l.iter().map(|e| e.name.as_str()).collect::<Vec<_>>())).collect();
    assert_eq!(names, [("Websites", vec!["a", "B"]), ("Other", vec!["b"])]);
    assert_eq!(b.m.entry().unwrap().name, "a", "the first is chosen");
    b.m.search = " B ".into();
    assert_eq!(b.m.sorted().map(|(_, l)| l.len()).sum::<usize>(), 2);
    assert!(b.heard().is_empty());
}

#[test]
fn a_shown_secret_goes_by_itself() {
    let mut b = Bench::open(&two());
    b.m.pick([1; 16]);
    b.m.ask_secret(Purpose::Show);
    let (n, m) = b.one();
    assert_eq!(m, ToService::Secret { id: [1; 16], part: Part::Both, purpose: Purpose::Show });
    assert!(b.m.asking() && b.m.shown.is_none());
    // Not twice.
    b.m.ask_secret(Purpose::Show);
    assert!(b.heard().is_empty());
    b.says(n, secret("p", "n"));
    b.list(&two());
    let s = b.m.shown.as_ref().unwrap();
    assert_eq!((s.password.as_deref(), s.note.as_deref()), (Some("p"), Some("n")));
    b.m.tick(Instant::now() + Duration::from_secs(29));
    assert!(b.m.shown.is_some());
    b.m.tick(Instant::now() + SHOWN);
    assert!(b.m.shown.is_none());
    // Another chosen, before and after the answer.
    for early in [true, false] {
        b.m.pick([1; 16]);
        b.m.ask_secret(Purpose::Show);
        let (n, _) = b.one();
        if early {
            b.m.pick([2; 16]);
        }
        b.says(n, secret("p", "n"));
        b.list(&two());
        assert_eq!(b.m.shown.is_some(), !early);
        b.m.pick([2; 16]);
        assert!(b.m.shown.is_none());
    }
    // An answer nobody asked for shows nothing.
    b.says(9999, secret("p", "n"));
    assert!(b.m.shown.is_none());
}

#[test]
fn a_copy_is_copied_and_not_shown() {
    let mut b = Bench::open(&two());
    b.m.pick([1; 16]);
    b.m.ask_secret(Purpose::Copy);
    let (n, m) = b.one();
    assert_eq!(m, ToService::Secret { id: [1; 16], part: Part::Password, purpose: Purpose::Copy });
    b.says(n, secret("p", ""));
    let effects = b.m.effects();
    assert!(matches!(&effects[..], [Effect::Copy(p)] if p[..] == *b"p"));
    assert!(b.m.shown.is_none() && b.m.note.starts_with("Copied"));
    // What was there before is told first; then ours; then that it went.
    b.m.clipboard(false, false);
    assert!(b.m.note.starts_with("Copied"));
    b.m.clipboard(true, false);
    b.m.clipboard(false, false);
    assert_eq!(b.m.note, "");
    let _ = b.heard();
    // Refused, with the wait.
    b.m.ask_secret(Purpose::Copy);
    let (n, _) = b.one();
    b.says(n, FromService::Refused { why: Refusal::Declined, wait: 10 });
    assert_eq!(b.m.note, "Not allowed. Ask again in 10 seconds.");
    assert!(b.m.effects().is_empty() && !b.m.asking());
}

#[test]
fn a_new_entry() {
    let mut b = Bench::open(&[]);
    assert!(b.m.entry().is_none());
    b.m.add();
    let f = b.m.form.as_ref().unwrap();
    assert!(f.made && !f.touched && f.password.as_ref().unwrap().len() == 18);
    b.m.save();
    assert!(b.heard().is_empty() && !b.m.form.as_ref().unwrap().error.is_empty(), "no name");
    b.m.typed(Typed::Name(" Library ".into()));
    b.m.typed(Typed::Length(30));
    b.m.typed(Typed::Symbols);
    b.m.typed(Typed::Digits);
    b.m.typed(Typed::Letters);
    let f = b.m.form.as_ref().unwrap();
    assert!(f.recipe.letters && f.password.as_ref().unwrap().bytes().all(|b| b.is_ascii_alphabetic()), "the last kind");
    let made = f.password.clone().unwrap();
    assert_eq!(made.len(), 30);
    b.m.save();
    let (n, ToService::Put(p)) = b.one() else { panic!() };
    assert_eq!((p.id, p.name.as_str(), &p.note), (None, "Library", &Edit::Keep));
    assert_eq!(p.password, Edit::Set(Wiping(made.into())));
    // Not twice, and nothing is typed into it now.
    b.m.save();
    b.m.typed(Typed::Name("x".into()));
    assert!(b.heard().is_empty());
    // It could not be kept: still there, to try again.
    b.says(n, FromService::Refused { why: Refusal::NotSaved, wait: 0 });
    assert_eq!(b.m.form.as_ref().unwrap().name, " Library ");
    b.m.save();
    let (n, _) = b.one();
    b.says(n, FromService::Done(Some([7; 16])));
    assert!(b.m.form.is_none());
    b.list(&[entry(1, kind::WEB, "A"), entry(7, kind::WEB, "Library")]);
    assert_eq!(b.m.entry().unwrap().name, "Library");
}

#[test]
fn a_change_keeps_what_the_window_does_not_know() {
    let mut b = Bench::open(&two());
    b.m.pick([1; 16]);
    b.m.edit();
    b.m.typed(Typed::User("me".into()));
    b.m.save();
    let (_, ToService::Put(p)) = b.one() else { panic!() };
    assert_eq!((p.id, p.changed, p.password, p.note), (Some([1; 16]), 7, Edit::Keep, Edit::Keep));
    assert!(b.m.saving());
    // Shown first: it is there to be put right. Emptied, it goes.
    b.m.form = None;
    b.m.ask_secret(Purpose::Show);
    let (n, _) = b.one();
    b.says(n, secret("p", "n"));
    b.list(&two());
    b.m.edit();
    assert!(b.m.shown.is_none());
    let f = b.m.form.as_ref().unwrap();
    assert_eq!((f.password.as_deref(), f.note.as_ref().unwrap().borrow().text().as_str()), (Some("p"), "n"));
    b.m.typed(Typed::Password(String::new()));
    b.m.save();
    let (_, ToService::Put(p)) = b.one() else { panic!() };
    assert_eq!((p.password, p.note), (Edit::Clear, Edit::Set(Wiping(b"n".to_vec()))));
    // One without a password has a field for it at once.
    b.m.form = None;
    b.m.list[0].has_password = false;
    b.m.pick(b.m.list[0].id);
    b.m.edit();
    assert_eq!(b.m.form.as_ref().unwrap().password.as_deref(), Some(""));
    let long = "x".repeat(window::PASSWORD_MOST + 1);
    b.m.typed(Typed::Password(long));
    b.m.save();
    assert!(b.heard().is_empty() && b.m.form.as_ref().unwrap().error.contains("password"));
}

/// Shown and then edited: what nobody touched goes when its time is up.
#[test]
fn what_was_shown_does_not_stay_in_the_form() {
    let late = || Instant::now() + SHOWN + Duration::from_secs(1);
    let form = |b: &Bench| {
        let f = b.m.form.as_ref().unwrap();
        (f.password.clone(), f.note.as_ref().map(|n| n.borrow().text()))
    };
    let mut b = Bench::open(&two());
    b.m.pick([1; 16]);
    for touch in [None, Some(Typed::User("me".into())), Some(Typed::Note), Some(Typed::Password("new".into()))] {
        b.m.ask_secret(Purpose::Show);
        let (n, _) = b.one();
        b.says(n, secret("p", "n"));
        b.list(&two());
        b.m.edit();
        assert!(b.m.shown_until().is_some());
        b.m.tick(Instant::now());
        assert_eq!(form(&b), (Some("p".into()), Some("n".into())));
        let typed = touch.clone();
        touch.into_iter().for_each(|t| b.m.typed(t));
        b.m.tick(late());
        let left = match typed {
            Some(Typed::Note) => (None, Some("n".into())),
            Some(Typed::Password(_)) => (Some("new".into()), None),
            _ => (None, None),
        };
        assert_eq!(form(&b), left);
        assert!(b.m.shown_until().is_none());
        b.m.form = None;
    }
}

#[test]
fn what_is_being_saved_waits_for_the_answer() {
    let mut b = Bench::open(&two());
    b.m.pick([1; 16]);
    b.m.ask_secret(Purpose::Show);
    let (n, _) = b.one();
    b.says(n, secret("p", "n"));
    b.list(&two());
    b.m.edit();
    b.m.typed(Typed::Name("another".into()));
    b.m.save();
    let (n, _) = b.one();
    // No timer that ends at once, again and again.
    assert!(b.m.shown_until().is_none());
    b.m.hide();
    assert!(b.m.form.as_ref().unwrap().password.is_some());
    b.says(n, FromService::Refused { why: Refusal::Declined, wait: 0 });
    b.m.tick(Instant::now());
    let f = b.m.form.as_ref().unwrap();
    assert!(f.password.is_none() && f.note.is_none() && f.name == "another");
}

#[test]
fn an_older_store_is_said_to_be_one() {
    let mut b = Bench::open(&two());
    b.state(State::Closed);
    b.m.news(News::Said(0, FromService::State { state: State::Open, read_only: false, older: true }));
    b.list(&two());
    assert_eq!(b.m.note, PUT_BACK);
}

#[test]
fn a_lock_takes_everything() {
    let mut b = Bench::open(&two());
    b.m.pick([1; 16]);
    b.m.ask_secret(Purpose::Show);
    let (n, _) = b.one();
    b.says(n, secret("p", "n"));
    b.list(&two());
    b.m.ask_secret(Purpose::Copy);
    let (n, _) = b.one();
    b.state(State::Closed);
    assert!(b.m.shown.is_none() && b.m.list.is_empty() && !b.m.asking());
    assert_eq!((b.m.page(), b.m.note.as_str()), (Page::Store(State::Closed), ""));
    // Late, for a store that is closed.
    b.says(n, secret("p", ""));
    assert!(b.m.effects().is_empty());
    b.state(State::Open);
    b.list(&two());
    b.m.add();
    b.m.typed(Typed::Name("x".into()));
    b.state(State::Closed);
    assert!(b.m.form.is_none() && b.m.note.contains("not saved"));
    // Open… asks once.
    b.m.go();
    b.m.go();
    assert!(matches!(b.m.effects()[..], [Effect::Unlock]) && b.m.asking());
    b.m.news(News::Unlocked(Some(vergence_dm::elevate::DECLINED.into())));
    assert!(!b.m.asking() && b.m.note.is_empty());
}

#[test]
fn making_a_store_outlives_the_changes_it_brings() {
    let mut b = Bench::new();
    b.state(State::None);
    b.m.go();
    let (n, ToService::SetUp(Purpose::Make)) = b.one() else { panic!() };
    b.m.go();
    assert!(b.heard().is_empty());
    b.state(State::Open);
    b.says(n, FromService::Done(None));
    assert!(!b.m.asking());
    b.list(&[]);
    b.state(State::OtherPassword);
    b.m.go();
    let [(_, ToService::Older), (n, ToService::SetUp(Purpose::Change))] = b.heard()[..] else { panic!() };
    b.says(n, FromService::Refused { why: Refusal::NoPassword, wait: 0 });
    assert!(b.m.note.contains("no password") && !b.m.asking());
}

fn older(counter: u64, key: u8) -> Older {
    Older { counter, key_id: [key; 16], saved_at: 1_700_000_000 + counter }
}

#[test]
fn a_damaged_store_leads_back() {
    let mut b = Bench::new();
    b.state(State::Damaged);
    let (n, ToService::Older) = b.one() else { panic!() };
    // Nothing to go back to is known of yet.
    b.m.go();
    assert!(b.m.back.is_none() && b.heard().is_empty());
    let list = FromService::Older { now: [0; 16], all: vec![older(5, 1), older(4, 2)] };
    b.says(n, list.clone());
    b.m.go();
    let (n, ToService::Older) = b.one() else { panic!() };
    b.says(n, list);
    // Which key the damaged one had is not known, so nothing is said of keys.
    assert!(b.m.back.is_some() && b.m.older.as_ref().unwrap().iter().all(|c| !c.other_key));
    b.m.choose_copy(1);
    b.m.go_back();
    b.m.go_back();
    let (n, ToService::Back(which)) = b.one() else { panic!() };
    assert_eq!(which, older(4, 2));
    // It moved on: said, and asked again.
    b.says(n, FromService::Refused { why: Refusal::Gone, wait: 0 });
    let (n, ToService::Older) = b.one() else { panic!() };
    assert!(b.m.back.is_some() && b.m.note.contains("not there any more"));
    b.says(n, FromService::Older { now: [0; 16], all: vec![older(5, 1)] });
    b.m.go_back();
    assert!(b.heard().is_empty(), "the one that was chosen is gone");
    b.m.choose_copy(0);
    b.m.go_back();
    let (n, ToService::Back(_)) = b.one() else { panic!() };
    // Open before vdm's last word: the answer is still taken.
    b.state(State::Open);
    assert!(b.m.back.is_none());
    b.list(&two());
    b.says(n, FromService::Done(None));
    assert!(b.m.note.starts_with("These are your passwords as they were") && !b.m.note.contains("recovery key"));
    b.list(&two());
    // The other way round: said once it is open.
    b.state(State::OtherMachine);
    b.m.go();
    let (n, ToService::SetUp(Purpose::Recover)) = b.heard().pop().unwrap() else { panic!() };
    b.says(n, FromService::Done(None));
    b.state(State::Open);
    assert!(b.m.note.contains("stays the same"), "{}", b.m.note);
    b.list(&two());
}

#[test]
fn back_from_the_open_list_and_a_new_key() {
    let mut b = Bench::open(&two());
    b.m.open_back();
    let (n, ToService::Older) = b.one() else { panic!() };
    b.says(n, FromService::Older { now: [1; 16], all: vec![older(5, 1), older(4, 2)] });
    assert!(!b.m.can_go_back() && !b.m.can_make_key());
    b.m.choose_copy(1);
    b.m.go_back();
    let (n, ToService::Back(_)) = b.one() else { panic!() };
    b.says(n, FromService::Done(None));
    assert!(b.m.back.is_none() && b.m.note.contains("recovery key you had then"));
    b.list(&two()[..1]);
    assert_eq!(b.m.list.len(), 1);
    b.m.new_key();
    let (n, ToService::SetUp(Purpose::NewKey)) = b.one() else { panic!() };
    assert!(b.m.asking() && !b.m.can_go_back());
    b.says(n, FromService::Done(None));
    assert!(b.m.note.contains("new recovery key"));
    // What is being typed is not to be lost to it.
    b.m.add();
    b.m.open_back();
    b.m.new_key();
    assert!(b.m.back.is_none() && b.heard().is_empty());
    // From another machine: the one button.
    b.state(State::OtherMachine);
    b.m.go();
    assert!(matches!(b.heard()[..], [(_, ToService::Older), (_, ToService::SetUp(Purpose::Recover))]));
}

#[test]
fn a_backup_is_said_to_be_one_once_it_is() {
    let mut b = Bench::open(&two());
    assert_eq!(b.m.backed_up, (7, 2));
    b.m.back_up("/stick/Passwords".into());
    b.m.back_up("/stick/twice".into());
    assert!(!b.m.can_restore() && !b.m.can_go_back());
    let (n, ToService::Sealed(0)) = b.one() else { panic!() };
    b.says(n, FromService::Sealed { of: 5, bytes: vec![1, 2, 3] });
    let (n, ToService::Sealed(3)) = b.one() else { panic!() };
    b.says(n, FromService::Sealed { of: 5, bytes: vec![4, 5] });
    let [Effect::Write(1, to, bytes)] = &b.m.effects()[..] else { panic!() };
    assert_eq!((to.to_str(), &bytes[..]), (Some("/stick/Passwords"), &[1, 2, 3, 4, 5][..]));
    assert!(b.heard().is_empty() && !b.m.can_back_up(), "not before it is written");
    b.m.news(News::Written(1, to.clone(), Ok(())));
    let (n, ToService::BackedUp) = b.one() else { panic!() };
    assert!(b.m.note.starts_with("Backed up as “Passwords”") && b.m.can_back_up());
    b.says(n, FromService::Done(None));
    b.list(&two());
    // A disk that is full; a file that is not the one that is open.
    b.m.back_up("/stick/a".into());
    let (n, _) = b.one();
    b.says(n, FromService::Sealed { of: 1, bytes: vec![1] });
    b.m.effects();
    b.m.news(News::Written(2, "/stick/a".into(), Err("No backup was made: no room.".into())));
    assert!(b.heard().is_empty() && b.m.note.contains("No backup was made: no room"));
    b.m.back_up("/stick/a".into());
    let (n, _) = b.one();
    b.says(n, FromService::Refused { why: Refusal::Damaged, wait: 0 });
    assert!(b.m.note.contains("the file on the disk is damaged") && b.m.can_back_up());
    // Locked on the way: the service is told of none.
    b.m.back_up("/stick/a".into());
    b.one();
    b.state(State::Closed);
    b.m.news(News::Written(4, "/stick/a".into(), Ok(())));
    assert!(b.heard().is_empty());
    // Nor is it taken for the one made after the next login.
    b.state(State::Open);
    b.list(&two());
    b.m.back_up("/stick/a".into());
    let (n, _) = b.one();
    b.m.news(News::Written(4, "/stick/a".into(), Ok(())));
    assert!(b.heard().is_empty() && b.m.note == "Backing up…");
    b.says(n, FromService::Sealed { of: 1, bytes: vec![1] });
    assert!(matches!(b.m.effects()[..], [Effect::Write(5, ..)]));
    b.m.news(News::Written(5, "/stick/a".into(), Ok(())));
    assert!(matches!(b.one(), (_, ToService::BackedUp)));
}

#[test]
fn a_backup_goes_in_parts() {
    let mut b = Bench::open(&two());
    let len = window::PART_MOST + 1;
    b.m.news(News::Read(Ok(vec![3; len])));
    let (n, ToService::Restore { from: 0, of, bytes }) = b.one() else { panic!() };
    assert_eq!((of as usize, bytes.len()), (len, window::PART_MOST));
    assert!(!b.m.asking() && !b.m.can_restore());
    b.says(n, FromService::Done(None));
    let (n, ToService::Restore { from, bytes, .. }) = b.one() else { panic!() };
    assert_eq!((from as usize, bytes.len()), (window::PART_MOST, 1));
    assert!(b.m.asking());
    b.says(n, FromService::Added { added: 1, here: 2, left: 3 });
    assert_eq!(b.m.note, "1 entry was added; 2 were here already. 3 from a newer version of Vergence were left out.");
    b.list(&two());
    // Where there is none: the store is another then.
    b.state(State::None);
    assert!(b.m.can_restore());
    b.m.news(News::Read(Ok(vec![3; 5])));
    let (n, _) = b.one();
    b.says(n, FromService::Refused { why: Refusal::Damaged, wait: 0 });
    assert!(b.m.note.contains("not a backup") && b.m.can_restore());
    b.m.news(News::Read(Ok(vec![3; 5])));
    let (n, _) = b.one();
    b.state(State::Open);
    b.list(&two());
    b.says(n, FromService::Done(None));
    assert!(b.m.note.contains("as they were in the backup"));
    b.list(&two());
    b.state(State::Closed);
    assert!(!b.m.can_restore());
    b.m.news(News::Read(Err("not a file".into())));
    assert!(b.m.note.contains("could not be read: not a file"));
}

fn a_file(rows: &str) -> News {
    static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let at = std::env::temp_dir().join(format!("vergence-passwords-model-{}-{n}", std::process::id()));
    std::fs::write(&at, format!("name,url,username,password\n{rows}")).unwrap();
    let read = import::read(&at);
    std::fs::remove_file(&at).unwrap();
    News::ToImport(read)
}

#[test]
fn a_file_is_looked_at_and_then_brought_in() {
    let list = [Entry { place: "https://shop.example".into(), user: "pat".into(), ..entry(1, kind::WEB, "shop") }];
    let rows = "Shop,https://shop.example,pat,a\nBank,https://bank.example,pat,b\nClub,https://club.example,pat,c\n";
    let mut b = Bench::open(&list);
    assert!(b.m.can_import());
    b.m.news(a_file(rows));
    let i = b.m.import.as_ref().unwrap();
    assert_eq!((i.count(), i.here().count()), (2, 1));
    assert!(b.heard().is_empty() && !b.m.can_import() && !b.m.can_back_up() && !b.m.on_list());
    // Left, and nothing was sent.
    b.m.leave_import();
    assert!(b.heard().is_empty());
    let i = b.m.import.as_ref().unwrap();
    assert!(i.left && i.found.entries.iter().all(|p| p.password == Edit::Keep));
    b.m.import_now();
    assert!(b.heard().is_empty(), "not from there");
    // What is said of the file outlasts a lock, and goes with the file.
    b.state(State::Closed);
    b.state(State::Open);
    b.list(&list);
    let source = b.m.import.as_ref().unwrap().source.clone();
    b.m.news(News::Deleted(source, Ok(())));
    assert!(b.m.on_list());
    b.m.news(a_file(rows));
    b.m.leave_import();
    b.m.leave_import();
    assert!(b.m.on_list() && b.heard().is_empty());
    // All of it, one by one, the one that is here already beside it.
    b.m.news(a_file(rows));
    b.m.import_also();
    b.m.import_now();
    b.m.import_now();
    for (n, name) in ["Bank", "Club", "Shop (imported)"].into_iter().enumerate() {
        let (number, ToService::Import { n: i, of: 3, put }) = b.one() else { panic!() };
        assert_eq!((i as usize, put.name.as_str(), put.id), (n, name, None));
        b.m.leave_import();
        assert!(b.m.import.as_ref().unwrap().done.is_none(), "not while it is on its way");
        b.says(number, FromService::Done(None));
    }
    b.list(&list);
    let i = b.m.import.as_ref().unwrap();
    assert_eq!(i.done, Some(3));
    assert!(i.found.entries.iter().all(|p| p.password == Edit::Keep), "no secret stays");
    // The page about the file is still there after a lock.
    b.state(State::Closed);
    b.state(State::Open);
    b.list(&list);
    assert!(b.m.import.is_some());
    let source = b.m.import.as_ref().unwrap().source.clone();
    b.m.news(News::Deleted(source.clone(), Err("no".into())));
    assert!(b.m.import.is_some() && b.m.note == "no");
    b.m.news(News::Deleted(source.clone(), Ok(())));
    assert!(b.m.on_list() && b.m.note.contains(&source.name()));
}

#[test]
fn an_import_that_does_not_go_through() {
    let rows = "Bank,https://bank.example,pat,b\nClub,https://club.example,pat,c\n";
    let mut b = Bench::open(&two());
    b.m.news(a_file(rows));
    b.m.import_now();
    let (n, _) = b.one();
    b.says(n, FromService::Refused { why: Refusal::TooBig, wait: 0 });
    assert_eq!(b.m.note, "Nothing was imported. There is no room for more in the file.");
    // Again, all of it from the start.
    b.m.import_now();
    let (n, ToService::Import { n: 0, of: 2, .. }) = b.one() else { panic!() };
    // A lock on the way: what was in the file goes, and that is said.
    b.state(State::Closed);
    assert!(b.m.import.is_none() && b.m.note.contains("nothing was imported"));
    b.says(n, FromService::Done(None));
    assert!(b.heard().is_empty());
    // None that is new: nothing to do.
    b.state(State::Open);
    b.list(&[Entry { place: "bank.example".into(), user: "pat".into(), ..entry(1, kind::WEB, "b") }]);
    b.m.news(a_file("Bank,https://bank.example,pat,b\n"));
    b.m.import_now();
    assert!(b.heard().is_empty() && b.m.import.is_some());
    b.m.leave_import();
    b.m.leave_import();
    b.m.news(News::ToImport(Err("no such file".into())));
    assert!(b.m.on_list() && b.m.note == "no such file");
}

#[test]
fn an_export_and_what_becomes_of_its_file() {
    let at = std::env::temp_dir().join(format!("vergence-passwords-model-{}", std::process::id()));
    let made = |b: &mut Bench| {
        assert!(b.m.can_export());
        b.m.export(at.clone());
        assert!(matches!(&b.m.effects()[..], [Effect::MakeFile(p)] if *p == at));
        b.m.news(News::FileMade(at.clone(), Ok(File::create(&at).unwrap())));
        assert!(!b.m.can_export() && b.m.exporting() && !b.m.on_list());
        let (n, ToService::Export) = b.one() else { panic!() };
        n
    };
    let gone = |b: &mut Bench| matches!(&b.m.effects()[..], [Effect::Discard(p, _)] if *p == at);
    let mut b = Bench::open(&two());
    let n = made(&mut b);
    b.says(n, FromService::Refused { why: Refusal::Declined, wait: 0 });
    assert!(gone(&mut b) && b.m.note == "Nothing was exported. Not allowed.");
    // A lock: its refusal comes before it, or not at all.
    for told in [true, false] {
        let n = made(&mut b);
        if told {
            b.says(n, FromService::Refused { why: Refusal::Closed, wait: 0 });
        }
        b.state(State::Closed);
        assert!(gone(&mut b) && (told || b.m.note.contains("nothing was exported")));
        b.state(State::Open);
        b.list(&two());
    }
    // Given up in the window.
    made(&mut b);
    assert!(b.m.cancel_export() && gone(&mut b) && !b.m.exporting());
    assert!(matches!(b.one(), (_, ToService::Cancel)));
    b.state(State::Closed);
    b.state(State::Open);
    b.list(&two());
    // Locked before the file was there.
    b.m.export(at.clone());
    b.m.effects();
    b.state(State::Closed);
    b.m.news(News::FileMade(at.clone(), Ok(File::create(&at).unwrap())));
    assert!(gone(&mut b) && b.heard().is_empty());
    b.state(State::Open);
    b.list(&two());
    let n = made(&mut b);
    b.says(n, FromService::Exported { entries: 2, partly: 0 });
    assert!(matches!(&b.m.effects()[..], [Effect::LookAt(_, _, 2, 0)]));
    // Done: not given up any more, whatever comes before it was looked at.
    assert!(!b.m.cancel_export() && b.heard().is_empty());
    let file = File::open(&at).unwrap();
    let source = Source::of(&at, &file.metadata().unwrap());
    b.m.news(News::Exported(at.clone(), Some(source.clone()), 2, 0));
    // It is said of the file until the person has seen it, a lock between or not.
    b.state(State::Closed);
    b.state(State::Open);
    b.list(&two());
    assert!(b.m.exported.is_some() && !b.m.on_list() && !b.m.can_export());
    // One deleted earlier, and then this one.
    let other = Source::of(Path::new("other"), &file.metadata().unwrap());
    b.m.news(News::Deleted(other, Ok(())));
    assert!(b.m.exported.is_some());
    b.m.news(News::Deleted(source.clone(), Ok(())));
    assert!(b.m.on_list() && b.m.note.contains(&source.name()));
    // The service ends in the middle.
    made(&mut b);
    b.m.news(News::Down);
    assert!(gone(&mut b));
    std::fs::remove_file(&at).unwrap();
}

#[test]
fn no_service_an_old_one_and_not_this_window() {
    let mut b = Bench::open(&two());
    b.m.news(News::Down);
    assert_eq!((b.m.page(), b.m.list.len()), (Page::NoService, 0));
    b.m.ask_secret(Purpose::Show);
    b.m.add();
    b.m.typed(Typed::Name("x".into()));
    b.m.save();
    let (ours, _service) = UnixStream::pair().unwrap();
    b.m.news(News::Up(ours));
    b.m.silent();
    assert_eq!(b.m.page(), Page::Old);
    // One that hangs up at the first word.
    let mut b = Bench::new();
    b.m.news(News::Down);
    b.m.news(News::Old);
    b.m.news(News::Down);
    assert_eq!(b.m.page(), Page::Old);
    b.state(State::Closed);
    assert_eq!(b.m.page(), Page::Store(State::Closed), "the new one is there");
    let mut b = Bench::new();
    b.m.silent();
    assert_eq!(b.m.page(), Page::Waiting, "it has said hello");
    b.says(0, FromService::Refused { why: Refusal::NotHere, wait: 0 });
    b.m.news(News::Down);
    assert_eq!(b.m.page(), Page::NotHere);
}

#[test]
fn only_a_website_is_opened() {
    for (place, link) in [
        ("https://shop.example/a?b", Some("https://shop.example/a?b")),
        ("HTTP://shop.example", Some("HTTP://shop.example")),
        (" shop.example/in ", Some("https://shop.example/in")),
        ("file:///etc/passwd", None),
        ("javascript:alert(1)", None),
        ("--help.x", None),
        ("/etc/a.conf", None),
        ("a shop.example", None),
        ("shop", None),
        ("", None),
    ] {
        assert_eq!(web_link(place).as_deref(), link, "{place}");
    }
}

#[test]
fn what_is_not_known_is_still_said_after_it_closed() {
    let not_known = FromService::Refused { why: Refusal::NotKnown, wait: 0 };
    let mut b = Bench::open(&two());
    let ends = |b: &mut Bench, n: u32, m: &FromService, says: &[&str]| {
        b.says(n, m.clone());
        b.state(State::Closed);
        assert!(says.iter().all(|s| b.m.note.contains(s)), "{}", b.m.note);
        assert!(!b.m.note.contains("othing was") && !b.m.note.contains("was not saved"), "{}", b.m.note);
        // And once it is open, but not at the next closing.
        b.state(State::Open);
        assert!(says.iter().all(|s| b.m.note.contains(s)), "{}", b.m.note);
        b.list(&two());
        b.state(State::Closed);
        assert_eq!(b.m.note, "");
        b.state(State::Open);
        b.list(&two());
    };
    b.m.new_key();
    let (n, _) = b.one();
    ends(&mut b, n, &not_known, &["It was changed, or it was not", "the old one too"]);
    b.m.new_key();
    let (n, _) = b.one();
    ends(&mut b, n, &FromService::Refused { why: Refusal::Closed, wait: 0 }, &["it is not used"]);
    b.m.news(a_file("Bank,https://bank.example,pat,b\n"));
    b.m.import_now();
    let (n, _) = b.one();
    ends(&mut b, n, &not_known, &["It was saved, or it was not"]);
    b.m.news(News::Read(Ok(vec![3; 5])));
    let (n, _) = b.one();
    ends(&mut b, n, &not_known, &["It was saved, or it was not"]);
    b.m.open_back();
    let (n, _) = b.one();
    b.says(n, FromService::Older { now: [1; 16], all: vec![older(5, 1), older(4, 2)] });
    b.m.choose_copy(1);
    b.m.go_back();
    let (n, _) = b.one();
    ends(&mut b, n, &not_known, &["both recovery keys"]);
    // The first of two may be the one that counts.
    b.state(State::OtherPassword);
    b.heard();
    for (why, says) in [
        (Refusal::NotKnown, "or it was not"),
        (Refusal::Declined, "from the try before"),
        (Refusal::Closed, "from the try before"),
    ] {
        b.m.set_up(Purpose::Change);
        let (n, _) = b.one();
        b.says(n, FromService::Refused { why, wait: 0 });
        b.state(State::Closed);
        assert!(b.m.note.contains(says) && b.m.note.contains("the old one too"), "{}", b.m.note);
    }
    b.state(State::None);
    b.m.news(News::Read(Ok(vec![3; 5])));
    let (n, _) = b.one();
    b.says(n, not_known);
    assert!(b.m.note.contains("both recovery keys"));
    // One that did not go through, and then one that did: nothing of the first.
    for purpose in [Purpose::Make, Purpose::Change, Purpose::StartAgain] {
        for why in [Refusal::Closed, Refusal::NotKnown] {
            for state_first in [true, false] {
                let mut b = Bench::new();
                b.state(State::None);
                b.heard();
                b.m.set_up(purpose);
                let (n, ToService::SetUp(_)) = b.one() else { panic!() };
                b.says(n, FromService::Refused { why, wait: 0 });
                b.state(State::None);
                assert!(b.m.note.contains("recovery key"));
                b.m.set_up(purpose);
                let (n, ToService::SetUp(_)) = b.one() else { panic!() };
                if state_first {
                    b.state(State::Open);
                }
                b.says(n, FromService::Done(None));
                if !state_first {
                    b.state(State::Open);
                }
                assert!(!b.m.note.contains("not used") && !b.m.note.contains("or it was not"), "{}", b.m.note);
            }
        }
    }
}
