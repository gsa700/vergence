use super::*;
use crate::body::kind;
use crate::crypto::hex;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use vergence_fuzz::{Rng, iters, mutate_once, trying};

const LEAST: Hardening = Hardening { passes: 3, memory_kib: 64 * 1024 };

/// A folder of the test's own, removed with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("vergence-keys-{}-{n}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Folder(path.join("keys"))
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The same files in another folder.
    fn copy(&self) -> Folder {
        let to = Folder::new();
        fs::create_dir(&to.0).unwrap();
        for f in fs::read_dir(&self.0).unwrap().flatten() {
            fs::copy(f.path(), to.0.join(f.file_name())).unwrap();
        }
        to
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.parent().unwrap());
    }
}

struct Keys {
    account: Key<32>,
    recovery: RecoveryKey,
}

const PASSWORD: &[u8] = "pass wörd".as_bytes();

impl Keys {
    fn new() -> Keys {
        Keys { account: Key::random().unwrap(), recovery: RecoveryKey::random().unwrap() }
    }

    fn unlock<'a>(&'a self, password: &'a [u8]) -> Unlock<'a> {
        Unlock::Password { password, account: &self.account }
    }

    fn create(&self, f: &Folder) -> Store {
        Store::create(&f.0, PASSWORD, &self.account, &self.recovery, LEAST).unwrap()
    }

    fn open(&self, f: &Folder) -> Result<Store, Error> {
        Store::open(&f.0, self.unlock(PASSWORD))
    }
}

fn add(store: &mut Store, name: &str, password: &str) -> Id {
    let id = store.add(kind::WEB).unwrap();
    assert!(store.set(&id, tag::NAME, name.as_bytes()).unwrap());
    assert!(store.set(&id, tag::PASSWORD, password.as_bytes()).unwrap());
    id
}

fn names(store: &Store) -> Vec<&str> {
    store.entries().iter().map(|e| e.text(tag::NAME).unwrap()).collect()
}

fn secret(store: &Store, id: &Id) -> Vec<u8> {
    store.secret(id, tag::PASSWORD).unwrap().unwrap().to_vec()
}

/// The version in that place now.
fn open_at(f: &Folder, version: u8, unlock: Unlock) -> Result<Store, Error> {
    let dir = Dir::open(&f.0)?;
    let which = older(&other(&dir, version).unwrap());
    Store::open_older(&dir, &which, unlock)
}

fn holds(bytes: &[u8], piece: &[u8]) -> bool {
    bytes.windows(piece.len()).any(|w| w == piece)
}

#[test]
fn made_filled_and_opened_both_ways() {
    let (f, k) = (Folder::new(), Keys::new());
    let mut s = k.create(&f);
    let id = add(&mut s, "Example Site", "hunter2 hunter2");
    s.save(Save::Change).unwrap();
    assert!(matches!(k.open(&f), Err(Error::Busy)), "one at a time");
    drop(s);
    let file = fs::read(f.file("store")).unwrap();
    assert!(!holds(&file, b"Example") && !holds(&file, b"hunter2"));
    for unlock in [k.unlock(PASSWORD), Unlock::Recovery(&k.recovery)] {
        let s = Store::open(&f.0, unlock).unwrap();
        assert_eq!((names(&s), secret(&s, &id)), (vec!["Example Site"], b"hunter2 hunter2".to_vec()));
        assert!(s.entries()[0].get(tag::PASSWORD).is_none(), "a secret only comes from secret()");
        let list = s.body.to_bytes().unwrap();
        assert!(holds(&list, b"Example") && !holds(&list, b"hunter2"), "sealed in memory too");
    }
}

#[test]
fn what_does_not_open_it() {
    let (f, k, other) = (Folder::new(), Keys::new(), Keys::new());
    drop(k.create(&f));
    assert!(matches!(Store::open(&f.0, k.unlock(b"pass word")), Err(Error::WrongPassword)));
    assert!(matches!(Store::open(&f.0, k.unlock(b"")), Err(Error::WrongPassword)));
    assert!(matches!(other.open(&f), Err(Error::OtherMachine)));
    assert!(matches!(Store::open(&f.0, Unlock::Recovery(&other.recovery)), Err(Error::WrongRecoveryKey)));
    let create = || Store::create(&f.0, PASSWORD, &k.account, &k.recovery, LEAST);
    assert!(matches!(create(), Err(Error::Exists)));
    fs::rename(f.file("store"), f.file("store.1")).unwrap();
    assert!(matches!(create(), Err(Error::OnlyOlder)), "never a new store where there was one");
    assert!(matches!(k.open(&f), Err(Error::OnlyOlder)));
    fs::remove_file(f.file("store.1")).unwrap();
    assert!(matches!(k.open(&f), Err(Error::Missing)));
}

#[test]
fn any_change_is_refused() {
    let (f, k) = (Folder::new(), Keys::new());
    let mut s = k.create(&f);
    add(&mut s, "a", "b");
    let (_, file) = sealed_file(&s.header, &s.key, &s.body).unwrap();
    // The stored key opens the wraps once; every bit is then tried on the
    // seals alone, since stretching the password for each would take an hour.
    let password = password_wrap_key(&s.header, PASSWORD, &k.account).unwrap();
    let recovery = recovery_wrap_key(&s.header, &k.recovery).unwrap();
    let opens = |file: &[u8]| {
        let Ok(h) = Header::parse(file) else { return (false, false, false) };
        (
            unwrap(&password, &h.password_bound(), &h.password_wrap).unwrap().is_some(),
            unwrap(&recovery, &h.recovery_bound(), &h.recovery_wrap).unwrap().is_some(),
            open_body(&h, &s.key, &file[LEN..]).is_ok(),
        )
    };
    assert_eq!(opens(&file), (true, true, true));
    for bit in 0..file.len() * 8 {
        let mut file = file.clone();
        file[bit / 8] ^= 1 << (bit % 8);
        let (by_password, by_recovery, body) = opens(&file);
        assert!(!body, "bit {bit}");
        let at = bit / 8;
        assert!(!by_password || (128..248).contains(&at) || at >= LEN, "the password wrap, bit {bit}");
        assert!(!by_recovery || (32..128).contains(&at) || (200..264).contains(&at) || at >= LEN, "bit {bit}");
    }
}

#[test]
fn a_secret_opens_only_where_it_belongs() {
    let (f, k) = (Folder::new(), Keys::new());
    let mut s = k.create(&f);
    let (a, b) = (add(&mut s, "a", "secret a"), add(&mut s, "b", "secret b"));
    s.body.entries[1].fields[1] = s.body.entries[0].fields[1].clone();
    assert_eq!(secret(&s, &a), b"secret a");
    assert!(matches!(s.secret(&b, tag::PASSWORD), Err(Error::Damaged(_))), "moved to another entry");
    let mut moved = s.body.entries[0].fields[1].clone();
    moved.tag = tag::NOTE;
    s.body.entries[0].fields.push(moved);
    assert!(s.secret(&a, tag::NOTE).is_err(), "moved to another field");
}

#[test]
fn older_versions_are_kept_and_uses_push_none_out() {
    let (f, k) = (Folder::new(), Keys::new());
    let mut s = k.create(&f);
    for name in ["1", "2", "3", "4"] {
        add(&mut s, name, "x");
        s.save(Save::Change).unwrap();
    }
    for _ in 0..5 {
        s.save(Save::Use).unwrap();
    }
    let counter = s.counter();
    drop(s);
    assert_eq!(Dir::open(&f.0).unwrap().older().iter().map(|v| v.counter).collect::<Vec<_>>(), [4, 3, 2]);
    for (version, count) in [(1, 3), (2, 2), (3, 1)] {
        let s = open_at(&f, version, k.unlock(PASSWORD)).unwrap();
        assert_eq!(names(&s).len(), count, "version {version}");
    }
    // Put back: the counter goes on, and what was there is an older version.
    let mut s = open_at(&f, 3, k.unlock(PASSWORD)).unwrap();
    s.save(Save::Change).unwrap();
    drop(s);
    let s = k.open(&f).unwrap();
    assert_eq!((names(&s), s.counter()), (vec!["1"], counter + 1));
    drop(s);
    assert_eq!(names(&open_at(&f, 1, k.unlock(PASSWORD)).unwrap()), ["1", "2", "3", "4"]);
}

#[test]
fn a_change_of_keys_shuts_the_old_ones_out() {
    let (f, k, new) = (Folder::new(), Keys::new(), Keys::new());
    let mut s = k.create(&f);
    let id = add(&mut s, "a", "kept");
    // A sealed field from a later version, on the entry and on the store.
    let later = tag::SEALED | 99;
    s.set(&id, later, b"from later").unwrap();
    let own = seal_with_nonce(
        &secret_key(&s.header, &s.key).unwrap(),
        &secret_bound(&s.header, &[0; 16], later),
        b"the store's",
    );
    s.body.fields.push(Field { tag: later, bytes: Wiped(own.unwrap()) });
    s.save(Save::Change).unwrap();
    s.save(Save::Change).unwrap();
    let old = Key::from_slice(s.key.bytes()).unwrap().unwrap();

    assert!(matches!(s.change_keys(b"new", &k.account, Paper::Same(&new.recovery)), Err(Error::WrongRecoveryKey)));
    assert!(s.change_keys(b"new", &k.account, Paper::Same(&k.recovery)).unwrap());
    assert_eq!(secret(&s, &id), b"kept");
    drop(s);
    assert!(f.file("store.1").exists() && !f.file("store.2").exists() && !f.file("store.3").exists());
    assert!(matches!(k.open(&f), Err(Error::WrongPassword)));
    let mut s = Store::open(&f.0, Unlock::Recovery(&k.recovery)).unwrap();
    assert_eq!(&*s.secret(&id, later).unwrap().unwrap(), b"from later");
    let own = open_with_nonce(
        &secret_key(&s.header, &s.key).unwrap(),
        &secret_bound(&s.header, &[0; 16], later),
        &s.body.fields.iter().find(|f| f.tag == later).unwrap().bytes,
    );
    assert_eq!(&*own.unwrap().unwrap(), b"the store's");
    for name in ["store", "store.1"] {
        let file = fs::read(f.file(name)).unwrap();
        assert!(open_body(&Header::parse(&file).unwrap(), &old, &file[LEN..]).is_err(), "{name} under the old key");
    }

    assert!(s.change_keys(b"new", &new.account, Paper::New(&new.recovery)).unwrap());
    drop(s);
    assert!(matches!(Store::open(&f.0, k.unlock(b"new")), Err(Error::OtherMachine)));
    assert!(matches!(Store::open(&f.0, Unlock::Recovery(&k.recovery)), Err(Error::WrongRecoveryKey)));
    assert_eq!(secret(&Store::open(&f.0, new.unlock(b"new")).unwrap(), &id), b"kept");
    assert_eq!(secret(&Store::open(&f.0, Unlock::Recovery(&new.recovery)).unwrap(), &id), b"kept");
}

/// What each file in the folder holds, by the recovery key, the store first.
fn contents(f: &Folder, k: &Keys) -> Vec<String> {
    let read = |v| {
        let dir = Dir::open(&f.0).unwrap();
        let file = dir.read(v).ok()??;
        Store::read(dir, &file, Unlock::Recovery(&k.recovery)).ok().map(|s| names(&s).concat())
    };
    (0..=LAST).filter_map(read).collect()
}

/// Holds "123", with "12", "1" and "" as older versions.
fn with_versions(k: &Keys) -> Folder {
    let f = Folder::new();
    let mut s = k.create(&f);
    for name in ["1", "2", "3"] {
        add(&mut s, name, "x");
        s.save(Save::Change).unwrap();
    }
    drop(s);
    assert_eq!(contents(&f, k), ["123", "12", "1", ""]);
    f
}

/// A machine that stops before any step of a save, and again in the save after
/// that, has a whole store and everything it had before.
#[test]
fn stopped_anywhere_nothing_is_lost() {
    let k = Keys::new();
    let before = with_versions(&k);
    // The oldest is put back: only this save's own file and that version hold it.
    let put_back = |f: &Folder, version, stop| {
        let mut s = open_at(f, version, Unlock::Recovery(&k.recovery)).unwrap();
        s.dir.stop_before.set(stop);
        s.save(Save::Use).is_ok()
    };
    let change = |f: &Folder, stop| {
        let mut s = Store::open(&f.0, Unlock::Recovery(&k.recovery)).unwrap();
        add(&mut s, "4", "x");
        s.dir.stop_before.set(stop);
        s.save(Save::Change).is_ok()
    };
    let has = |all: &[String], what: &[&str]| what.iter().all(|w| all.iter().any(|a| a == w));
    let mut whole = 0;
    for first in 0.. {
        let f = before.copy();
        let done = change(&f, Some(first));
        let now = contents(&f, &k);
        assert!(has(&now, &["123", "12", "1"]), "stop {first}: {now:?}");
        assert!(now[0] == "1234" || (now[0] == "123" && has(&now, &[""])), "stop {first}: {now:?}");
        whole += usize::from(now[0] == "1234");
        if done {
            assert_eq!(now, ["1234", "123", "12", "1"]);
            assert!(!f.file("store.new").exists() && !f.file("copy.new").exists() && !f.file("store.4").exists());
            break;
        }
        assert!(first < 40);
    }
    assert!(whole > 1, "stops after the new store is in place too");
    for first in 0.. {
        let f = before.copy();
        if put_back(&f, 3, Some(first)) {
            assert_eq!(contents(&f, &k), ["", "123", "12", "1"]);
            break;
        }
        // In place already: a second time would be an ordinary save.
        if contents(&f, &k)[0].is_empty() {
            continue;
        }
        for second in 0.. {
            let f = f.copy();
            let version = (1..=LAST).filter(|v| f.file(&crate::disk::name(*v)).exists());
            let version = version.zip(contents(&f, &k).iter().skip(1)).find(|(_, c)| c.is_empty()).unwrap().0;
            let done = put_back(&f, version, Some(second));
            let now = contents(&f, &k);
            assert!(has(&now, &["123", "12", "1", ""]), "stops {first}, {second}: {now:?}");
            if done {
                break;
            }
            assert!(second < 40);
        }
    }
}

/// The same for a change of keys: the old store or the new one, and once it is
/// the new one nothing under the old key stays.
#[test]
fn a_change_of_keys_stopped_anywhere() {
    let k = Keys::new();
    let before = with_versions(&k);
    let (mut old, mut new) = (0, 0);
    for stop in 0.. {
        let f = before.copy();
        // One that was set aside, under the old key too.
        fs::copy(f.file("store.1"), f.file("store.refused")).unwrap();
        fs::set_permissions(f.file("store.refused"), fs::Permissions::from_mode(0o666)).unwrap();
        let mut s = k.open(&f).unwrap();
        let old_id = s.header.key_id;
        s.dir.stop_before.set(Some(stop));
        let done = s.change_keys(b"new", &k.account, Paper::Same(&k.recovery));
        let changed = s.header.key_id != old_id;
        assert_eq!(changed, done.is_ok(), "stop {stop}: an error means nothing changed");
        drop(s);
        let s = Store::open(&f.0, Unlock::Recovery(&k.recovery)).unwrap();
        assert_eq!((names(&s).len(), s.header.key_id != old_id), (3, changed), "stop {stop}");
        drop(s);
        assert!(!f.file("store.new").exists() && !f.file("copy.new").exists(), "stop {stop}");
        if changed {
            new += 1;
            for v in 1..=LAST {
                let Ok(Some(file)) = Dir::open(&f.0).unwrap().read(v) else { continue };
                assert!(Header::parse(&file).unwrap().key_id != old_id, "stop {stop}: version {v} under the old key");
            }
        } else {
            old += 1;
            assert_eq!(contents(&f, &k)[..4], ["123", "12", "1", ""], "stop {stop}");
        }
        if done.is_ok_and(|all| all) {
            break;
        }
        assert!(stop < 40);
    }
    assert!(old > 3 && new > 3, "{old} old, {new} new");
}

/// A store from before a change of keys, put back by hand: what was made after
/// it is not taken for a leftover.
#[test]
fn newer_versions_outlive_an_old_store_put_back() {
    let k = Keys::new();
    let f = with_versions(&k);
    let old = fs::read(f.file("store")).unwrap();
    let mut s = k.open(&f).unwrap();
    s.change_keys(b"new", &k.account, Paper::Same(&k.recovery)).unwrap();
    add(&mut s, "4", "x");
    s.save(Save::Change).unwrap();
    drop(s);
    fs::write(f.file("store"), &old).unwrap();
    for _ in 0..10 {
        k.open(&f).unwrap().save(Save::Use).unwrap();
    }
    assert!(has_content(&f, &k, "123"));
    assert_eq!(contents(&f, &k).len(), 2, "the store and the newer version");
    // As a version, and put back from there.
    fs::rename(f.file("store"), f.file("store.3")).unwrap();
    fs::rename(f.file("store.1"), f.file("store")).unwrap();
    let mut s = open_at(&f, 3, k.unlock(PASSWORD)).unwrap();
    assert!(matches!(s.change_keys(b"x", &k.account, Paper::Same(&k.recovery)), Err(Error::NotSaved)));
    s.save(Save::Use).unwrap();
    drop(s);
    let newer = contents(&f, &k).len();
    drop(k.open(&f).unwrap());
    assert_eq!(contents(&f, &k).len(), newer, "opening it removed nothing");
}

/// The folder on another machine: the recovery key opens it there, and it is
/// that machine's from then on. Nothing it came with is lost, wherever it stops.
#[test]
fn adopted_by_another_machine() {
    let (k, mut there) = (Keys::new(), Keys::new());
    let before = with_versions(&k);
    let (mut old, mut new) = (0, 0);
    for stop in 0.. {
        let f = before.copy();
        assert!(matches!(there.open(&f), Err(Error::OtherMachine)));
        let mut s = Store::open(&f.0, Unlock::Recovery(&k.recovery)).unwrap();
        let id = s.entries()[0].id;
        assert!(matches!(s.adopt(b"x", &there.account, &there.recovery, LEAST), Err(Error::WrongRecoveryKey)));
        s.adopt(PASSWORD, &there.account, &k.recovery, LEAST).unwrap();
        assert_eq!(secret(&s, &id), b"x");
        assert!(matches!(there.open(&before.copy()), Err(Error::OtherMachine)), "in memory alone so far");
        s.dir.stop_before.set(Some(stop));
        let done = s.save(Save::Use).is_ok();
        drop(s);
        let now = contents(&f, &k);
        for what in ["123", "12", "1"] {
            assert!(now.iter().any(|n| n == what), "stop {stop}: {now:?}");
        }
        match there.open(&f) {
            Ok(s) => {
                assert_eq!((names(&s), secret(&s, &id)), (vec!["1", "2", "3"], b"x".to_vec()));
                new += 1;
            }
            Err(Error::OtherMachine) => old += 1,
            Err(e) => panic!("stop {stop}: {e}"),
        }
        assert_eq!(contents(&f, &k).len(), now.len(), "opening it removed nothing");
        if done {
            // The recovery key is the one on the paper.
            there.recovery = RecoveryKey::parse(&k.recovery.to_text().unwrap()).unwrap();
            assert_eq!(contents(&f, &there), ["123", "123", "12", "1"]);
            break;
        }
        assert!(stop < 40);
    }
    assert!(old > 3 && new > 0, "{old} old, {new} new");
}

/// Back to a version under another key, and back from there: nothing is lost.
#[test]
fn back_and_forth_across_keys() {
    let (k, there) = (Keys::new(), Keys::new());
    let f = with_versions(&k);
    let adopt = |mut s: Store| {
        s.adopt(PASSWORD, &there.account, &k.recovery, LEAST).unwrap();
        s.save(Save::Change).unwrap();
        s
    };
    let mut s = adopt(Store::open(&f.0, Unlock::Recovery(&k.recovery)).unwrap());
    assert_eq!(contents_beside(&s, &k), ["123", "123", "12", "1"]);
    // One from before: this store's key does not open it, nor the password here.
    let older = s.dir().older();
    assert!(s.go_back(&older[1]).unwrap().is_none());
    let unlock = there.unlock(PASSWORD);
    assert!(matches!(Store::open_older(s.dir(), &older[1], unlock), Err(Error::OtherMachine)));
    add(&mut s, "4", "x");
    s.save(Save::Change).unwrap();
    // Found again, though every version has moved by one.
    let back = Store::open_older(s.dir(), &older[1], Unlock::Recovery(&k.recovery)).unwrap();
    let was = std::mem::replace(&mut s, adopt(back));
    drop(was);
    assert_eq!(contents_beside(&s, &k), ["12", "1234", "123", "123"]);
    // And forth: the login password opens that one.
    let last = s.dir().older()[0];
    let mut forth = Store::open_older(s.dir(), &last, there.unlock(PASSWORD)).unwrap();
    forth.save(Save::Change).unwrap();
    drop((s, forth));
    for _ in 0..2 {
        drop(there.open(&f).unwrap());
        assert_eq!(contents(&f, &k), ["1234", "12", "1234", "123"]);
    }
}

fn contents_beside(s: &Store, k: &Keys) -> Vec<String> {
    let read = |v| {
        let file = s.dir.read(v).ok()??;
        Store::read(s.dir.clone(), &file, Unlock::Recovery(&k.recovery)).ok().map(|s| names(&s).concat())
    };
    (0..=LAST).filter_map(read).collect()
}

/// With the store open, no password is needed for a version under its own key.
#[test]
fn back_with_the_open_store() {
    let k = Keys::new();
    let f = with_versions(&k);
    let s = k.open(&f).unwrap();
    let older = s.dir().older();
    let mut back = s.go_back(&older[1]).unwrap().unwrap();
    assert_eq!((names(&back), secret(&back, &back.entries()[0].id)), (vec!["1"], b"x".to_vec()));
    back.save(Save::Use).unwrap();
    assert_eq!(back.counter(), s.counter() + 1);
    let gone = Older { counter: 77, ..older[0] };
    assert!(matches!(back.go_back(&gone), Err(Error::Missing)));
    drop((s, back));
    assert_eq!(contents(&f, &k), ["1", "123", "12", "1"]);
}

/// A damaged store is set aside whole, pushes no version out, and stays. (One
/// whose key id is damaged cannot be told from another key's, and is a version.)
#[test]
fn a_damaged_store_is_kept_beside() {
    let k = Keys::new();
    let before = with_versions(&k);
    let len = fs::metadata(before.file("store")).unwrap().len() as usize;
    // The magic, the salt, the account's number, the body.
    for (at, back) in [(0, true), (40, true), (250, true), (LEN + 9, true), (len - 1, false)] {
        let f = before.copy();
        let mut bytes = fs::read(f.file("store")).unwrap();
        bytes[at] ^= 1;
        fs::write(f.file("store"), &bytes).unwrap();
        assert!(k.open(&f).is_err(), "{at}");
        let unlock = if back { k.unlock(PASSWORD) } else { Unlock::Recovery(&k.recovery) };
        let mut s = open_at(&f, 1, unlock).unwrap();
        if !back {
            s.adopt(PASSWORD, &k.account, &k.recovery, LEAST).unwrap();
        }
        s.save(Save::Change).unwrap();
        drop(s);
        for _ in 0..2 {
            drop(k.open(&f).unwrap());
            assert_eq!(contents(&f, &k)[..4], ["12", "12", "1", ""], "{at}");
            assert_eq!(fs::read(f.file("store.refused")).unwrap(), bytes, "{at}");
        }
        // A second one has a place of its own.
        fs::write(f.file("store"), b"nothing").unwrap();
        open_at(&f, 1, k.unlock(PASSWORD)).unwrap().save(Save::Change).unwrap();
        assert_eq!(fs::read(f.file("store.refused")).unwrap(), bytes);
        assert_eq!(fs::read(f.file("store.refused.2")).unwrap(), b"nothing");
    }
}

/// New keys made while the store was changed: nothing of that is lost.
#[test]
fn keys_made_beside_the_store() {
    let (k, new) = (Keys::new(), Keys::new());
    let f = with_versions(&k);
    let mut s = k.open(&f).unwrap();
    let fresh = s.blank().fill(PASSWORD, &k.account, &new.recovery).unwrap();
    let id = add(&mut s, "4", "y");
    s.save(Save::Change).unwrap();
    assert!(s.take(fresh).unwrap());
    assert_eq!(secret(&s, &id), b"y");
    drop(s);
    assert_eq!(names(&k.open(&f).unwrap()), ["1", "2", "3", "4"]);
    assert!(contents(&f, &k).is_empty(), "the old recovery key opens nothing");
    assert_eq!(contents(&f, &new), ["1234", "1234"]);
    // Another store's are not taken.
    let other = Folder::new();
    let fresh = k.create(&other).blank().fill(PASSWORD, &k.account, &k.recovery).unwrap();
    assert!(k.open(&f).unwrap().take(fresh).is_err());
}

fn has_content(f: &Folder, k: &Keys, what: &str) -> bool {
    contents(f, k).iter().any(|c| c == what)
}

#[test]
fn a_planted_counter_leaves_room_to_count() {
    let k = Keys::new();
    let f = with_versions(&k);
    let mut planted = fs::read(f.file("store.1")).unwrap();
    planted[200..208].copy_from_slice(&((1u64 << 62) - 1).to_le_bytes());
    fs::write(f.file("store.1"), &planted).unwrap();
    let mut s = open_at(&f, 2, k.unlock(PASSWORD)).unwrap();
    s.save(Save::Change).unwrap();
    s.save(Save::Change).unwrap();
    assert_eq!(s.dir().older().len(), 3);
}

#[test]
fn a_store_it_half_understands_is_only_read() {
    let (f, k) = (Folder::new(), Keys::new());
    let mut s = k.create(&f);
    let id = add(&mut s, "a", "x");
    s.set(&id, tag::MUST_KNOW | 50, b"?").unwrap();
    s.save(Save::Change).unwrap();
    drop(s);
    let mut s = k.open(&f).unwrap();
    assert!(s.read_only() && secret(&s, &id) == b"x");
    assert!(matches!(s.save(Save::Change), Err(Error::ReadOnly)) && matches!(s.remove(&id), Err(Error::ReadOnly)));
}

#[test]
fn files_that_are_not_the_persons_alone() {
    let (f, k) = (Folder::new(), Keys::new());
    drop(k.create(&f));
    let store = f.file("store");
    assert_eq!(fs::metadata(&store).unwrap().mode() & 0o777, 0o600);
    assert_eq!(fs::metadata(&f.0).unwrap().mode() & 0o777, 0o700);
    fs::hard_link(&store, f.file("other")).unwrap();
    assert!(matches!(k.open(&f), Err(Error::NotPrivate(_))), "two names");
    fs::rename(f.file("other"), f.file("elsewhere")).unwrap();
    fs::remove_file(&store).unwrap();
    symlink(f.file("elsewhere"), &store).unwrap();
    assert!(matches!(k.open(&f), Err(Error::NotPrivate(_))), "a link");
    fs::remove_file(&store).unwrap();
    fs::rename(f.file("elsewhere"), &store).unwrap();
    fs::set_permissions(&store, fs::Permissions::from_mode(0o620)).unwrap();
    assert!(matches!(k.open(&f), Err(Error::NotPrivate(_))), "others may write it");
    fs::set_permissions(&store, fs::Permissions::from_mode(0o600)).unwrap();
    k.open(&f).unwrap().save(Save::Change).unwrap();
    // Nor does such a file stop an older version from taking its place.
    // It is set aside whole, since it may be the newest there is.
    let refused = fs::read(&store).unwrap();
    fs::set_permissions(&store, fs::Permissions::from_mode(0o664)).unwrap();
    assert!(matches!(k.open(&f), Err(Error::NotPrivate(_))));
    open_at(&f, 1, k.unlock(PASSWORD)).unwrap().save(Save::Change).unwrap();
    k.open(&f).unwrap();
    assert_eq!(fs::read(f.file("store.refused")).unwrap(), refused);
    fs::remove_file(f.file("lock")).unwrap();
    symlink(f.file("elsewhere"), f.file("lock")).unwrap();
    assert!(matches!(k.open(&f), Err(Error::NotPrivate(_))), "the lock a link");
    assert!(!f.file("elsewhere").exists());
}

/// A file made by the first version, which every later one has to open.
#[test]
fn the_first_versions_file_opens() {
    let f = Folder::new();
    fs::create_dir(&f.0).unwrap();
    fs::write(f.file("store"), include_bytes!("../../tests/data/store-1")).unwrap();
    fs::set_permissions(f.file("store"), fs::Permissions::from_mode(0o600)).unwrap();
    let account = Key::from_slice(&hex::<32>(FIRST_ACCOUNT)).unwrap().unwrap();
    let recovery = RecoveryKey::parse(FIRST_RECOVERY.as_bytes()).unwrap();
    for unlock in [Unlock::Password { password: PASSWORD, account: &account }, Unlock::Recovery(&recovery)] {
        let s = Store::open(&f.0, unlock).unwrap();
        assert_eq!(names(&s), ["Example", "Machine"]);
        let e = &s.entries()[0];
        assert_eq!((e.kind, e.text(tag::PLACE), e.time(tag::MADE)), (kind::WEB, Some("https://example.org"), Some(1)));
        assert_eq!(secret(&s, &e.id), b"correct horse");
        assert_eq!(&*s.secret(&e.id, tag::NOTE).unwrap().unwrap(), "a nöte".as_bytes());
    }
}

const FIRST_ACCOUNT: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
/// The bytes 00 to 0f as a recovery key.
const FIRST_RECOVERY: &str = "1000G-40R40-M30E2-09185-GR38E-1ZFRZ";

/// Makes that file; run once, for a new format only:
/// STORE_OUT=<file> cargo test -p vergence-keys make_the_first -- --ignored --nocapture
#[test]
#[ignore = "makes a test's sample file"]
fn make_the_first_versions_file() {
    let f = Folder::new();
    let account = Key::from_slice(&hex::<32>(FIRST_ACCOUNT)).unwrap().unwrap();
    let recovery = RecoveryKey(Key::from_slice(&hex::<16>(FIRST_ACCOUNT)).unwrap().unwrap());
    println!("recovery key: {}", String::from_utf8_lossy(&recovery.to_text().unwrap()));
    let mut s = Store::create(&f.0, PASSWORD, &account, &recovery, LEAST).unwrap();
    let id = add(&mut s, "Example", "correct horse");
    s.set(&id, tag::PLACE, b"https://example.org").unwrap();
    s.set(&id, tag::MADE, &1u64.to_le_bytes()).unwrap();
    s.set(&id, tag::NOTE, "a nöte".as_bytes()).unwrap();
    let id = s.add(kind::MACHINE).unwrap();
    s.set(&id, tag::NAME, b"Machine").unwrap();
    s.save(Save::Change).unwrap();
    fs::copy(f.file("store"), std::env::var_os("STORE_OUT").unwrap()).unwrap();
}

/// Whatever is in the file, opening it ends in an answer.
#[test]
fn fuzz_file() {
    let (f, k) = (Folder::new(), Keys::new());
    let mut s = k.create(&f);
    add(&mut s, "a", "b");
    let (_, good) = sealed_file(&s.header, &s.key, &s.body).unwrap();
    let recovery = recovery_wrap_key(&s.header, &k.recovery).unwrap();
    let mut rng = Rng::new(0x7374_6f72);
    for _ in 0..iters(5_000) {
        let mut data = good.clone();
        for _ in 0..=rng.below(3) {
            if rng.one_in(2) && data.len() >= LEN {
                let at = rng.below(LEN);
                data[at] = rng.next_u64() as u8;
            } else {
                mutate_once(&mut rng, &mut data);
            }
        }
        trying("keys-file", &data);
        if let Ok(h) = Header::parse(&data) {
            assert!(h.hardening.sane());
            let _ = unwrap(&recovery, &h.recovery_bound(), &h.recovery_wrap).unwrap();
            assert!(open_body(&h, &s.key, &data[LEN..]).is_err() || data == good);
        }
    }
}

#[test]
fn a_backup_takes_the_place_of_what_is_there() {
    let (f, there, k, here) = (Folder::new(), Folder::new(), Keys::new(), Keys::new());
    let mut s = k.create(&f);
    let id = add(&mut s, "a", "one");
    s.save(Save::Change).unwrap();
    assert_eq!(s.backed_up(), (0, 2), "never");
    let file = s.sealed().unwrap();
    assert_eq!(file, fs::read(f.file("store")).unwrap());
    s.set_backed_up(500, s.changes()).unwrap();
    s.save(Save::Use).unwrap();
    assert_eq!(s.backed_up(), (500, 0));
    s.with(Save::Change, |s| s.remove(&id)).unwrap();
    assert_eq!(s.backed_up(), (500, 1));
    // With its own key, at once; what it replaces is kept.
    let mut back = s.open_own_backup(&file).unwrap().unwrap();
    back.save(Save::Change).unwrap();
    assert_eq!((names(&back), back.backed_up().1), (vec!["a"], 0), "the file it came from is its backup");
    drop((s, back));
    assert_eq!(names(&k.open(&f).unwrap()), ["a"]);
    assert_eq!(names(&open_at(&f, 1, k.unlock(PASSWORD)).unwrap()), [""; 0]);
    // On another machine, where there is nothing: by the recovery key alone.
    let dir = Dir::open(&there.0).unwrap();
    assert!(matches!(Store::open_backup(&dir, &file, here.unlock(PASSWORD)), Err(Error::OtherMachine)));
    assert!(matches!(Store::open_backup(&dir, &file, Unlock::Recovery(&here.recovery)), Err(Error::WrongRecoveryKey)));
    let mut s = Store::open_backup(&dir, &file, Unlock::Recovery(&k.recovery)).unwrap();
    s.adopt(b"new", &here.account, &k.recovery, LEAST).unwrap();
    assert!(!there.file("store").exists(), "nothing is written before the save");
    s.save(Save::Change).unwrap();
    drop((s, dir));
    let s = Store::open(&there.0, here.unlock(b"new")).unwrap();
    assert_eq!((names(&s), secret(&s, &id)), (vec!["a"], b"one".to_vec()));
}

#[test]
fn a_backup_is_of_the_file_that_is_open() {
    let (f, k) = (Folder::new(), Keys::new());
    let mut s = k.create(&f);
    let first = fs::read(f.file("store")).unwrap();
    add(&mut s, "a", "one");
    s.save(Save::Change).unwrap();
    let whole = fs::read(f.file("store")).unwrap();
    let mut bad = whole.clone();
    *bad.last_mut().unwrap() ^= 1;
    for other in [&first, &bad, &whole[..whole.len() - 1].to_vec()] {
        fs::write(f.file("store"), other).unwrap();
        assert!(matches!(s.sealed(), Err(Error::Damaged(_))));
    }
    fs::write(f.file("store"), &whole).unwrap();
    assert_eq!(s.sealed().unwrap(), whole);
    // Any bit of a backup changed: the open store's key does not open it.
    let mut rng = Rng::new(0x6261_636b);
    for _ in 0..200 {
        let mut bad = whole.clone();
        bad[rng.below(whole.len())] ^= 1 << rng.below(8);
        assert!(!matches!(s.open_own_backup(&bad), Ok(Some(_))));
    }
}

#[test]
fn only_what_is_missing_is_added() {
    let (f, g, k, l) = (Folder::new(), Folder::new(), Keys::new(), Keys::new());
    let mut s = k.create(&f);
    let both = add(&mut s, "both", "here");
    let site = add(&mut s, "Shop", "here");
    s.set(&site, tag::PLACE, b"https://Shop.example/").unwrap();
    s.set(&site, tag::USER, b"pat").unwrap();
    s.save(Save::Change).unwrap();
    let mut o = l.create(&g);
    let copy = |o: &mut Store, name: &str, place: &str, user: &str| {
        let id = add(o, name, "theirs");
        o.set(&id, tag::PLACE, place.as_bytes()).unwrap();
        o.set(&id, tag::USER, user.as_bytes()).unwrap();
        id
    };
    copy(&mut o, "another name", "https://shop.example", "pat");
    let other_user = copy(&mut o, "Shop", "https://shop.example", "sam");
    let (one, _two) = (copy(&mut o, "note one", "", ""), copy(&mut o, "note two", "", ""));
    let same_id = copy(&mut o, "renamed", "", "");
    o.body.entries.last_mut().unwrap().id = both;
    let newer = copy(&mut o, "from the future", "x", "");
    let field = |tag| Field { tag, bytes: Wiped(vec![1; 40]) };
    o.body.entries.last_mut().unwrap().fields.push(field(tag::MUST_KNOW | 99));
    assert_eq!(s.add_and_save(&o).unwrap(), Added { added: 3, here: 2, left: 1 });
    assert_eq!(names(&s), ["both", "Shop", "Shop", "note one", "note two"]);
    assert_eq!((secret(&s, &both), secret(&s, &site)), (b"here".to_vec(), b"here".to_vec()));
    assert_eq!((secret(&s, &other_user), secret(&s, &one)), (b"theirs".to_vec(), b"theirs".to_vec()));
    assert!(!s.read_only() && s.entries().iter().all(|e| e.id != newer && e.id != same_id));
    // The same once more adds nothing; and it opens again with all of it.
    let file = fs::read(f.file("store")).unwrap();
    assert_eq!(s.add_and_save(&o).unwrap(), Added { added: 0, here: 5, left: 1 });
    assert_eq!(fs::read(f.file("store")).unwrap(), file, "no version is pushed out for nothing");
    drop(s);
    let mut s = k.open(&f).unwrap();
    assert_eq!(secret(&s, &one), b"theirs");
    // One secret that does not open: nothing is added at all.
    o.body.entries[1].id = [7; 16];
    s.with(Save::Change, |s| s.remove(&other_user)).unwrap();
    let before = names(&s).len();
    assert!(s.add_and_save(&o).is_err());
    assert_eq!(names(&s).len(), before);
    // The same place and user name, but a computer's and not a page's.
    let mut one = l.create(&Folder::new());
    let id = copy(&mut one, "Shop", "https://shop.example", "pat");
    one.set_kind(&id, kind::WEB + 1).unwrap();
    assert_eq!(s.add_and_save(&one).unwrap().added, 1);
}

/// What is open is kept when an older version takes its place, whatever became
/// of its file.
#[test]
fn what_is_open_is_kept_whatever_the_file_is() {
    let k = Keys::new();
    let before = with_versions(&k);
    type Break = fn(&Path);
    let breaks: [(Break, bool); 5] = [
        (|p| fs::remove_file(p).unwrap(), false),
        (|p| fs::write(p, b"nothing").unwrap(), true),
        (|p| fs::set_permissions(p, fs::Permissions::from_mode(0o000)).unwrap(), true),
        (|p| fs::copy(p.with_file_name("store.1"), p).map(|_| ()).unwrap(), false),
        (|_| (), false),
    ];
    for (i, (break_it, aside)) in breaks.into_iter().enumerate() {
        let f = before.copy();
        let mut s = k.open(&f).unwrap();
        add(&mut s, "4", "y");
        s.save(Save::Change).unwrap();
        let which = older(&other(&s.dir, 2).unwrap());
        break_it(&f.file("store"));
        let mut back = s.go_back(&which).unwrap().unwrap();
        assert_eq!(s.keep_whole().unwrap(), i != 4, "{i}");
        back.replaces_whole();
        back.save(Save::Change).unwrap();
        drop((s, back));
        assert_eq!(names(&k.open(&f).unwrap()), ["1", "2"], "{i}");
        assert_eq!(names(&open_at(&f, 1, k.unlock(PASSWORD)).unwrap()), ["1", "2", "3", "4"], "{i}");
        assert_eq!(f.file("store.refused").exists(), aside, "{i}");
    }
}

/// A file nobody can read ends neither saving nor the ways back; nor does a
/// pipe in its place make anyone wait.
#[test]
fn a_file_that_cannot_be_read() {
    let (f, k) = (Folder::new(), Keys::new());
    let mut s = k.create(&f);
    add(&mut s, "1", "x");
    s.save(Save::Change).unwrap();
    drop(s);
    fs::set_permissions(f.file("store"), fs::Permissions::from_mode(0o000)).unwrap();
    assert!(matches!(k.open(&f), Err(Error::Io(_))));
    let mut s = open_at(&f, 1, k.unlock(PASSWORD)).unwrap();
    s.save(Save::Change).unwrap();
    drop(s);
    assert!(k.open(&f).is_ok() && f.file("store.refused").exists());
}

/// Put back from before a change of keys, worked on, and then replaced by a
/// backup from after it: the next opening removes nothing of that.
#[test]
fn a_backup_gives_no_version_up() {
    let (f, k, new) = (Folder::new(), Keys::new(), Keys::new());
    let mut s = k.create(&f);
    add(&mut s, "1", "x");
    s.save(Save::Change).unwrap();
    let old = fs::read(f.file("store")).unwrap();
    for _ in 0..5 {
        s.save(Save::Use).unwrap();
    }
    assert!(s.change_keys(PASSWORD, &k.account, Paper::New(&new.recovery)).unwrap());
    let backup = s.sealed().unwrap();
    drop(s);
    fs::write(f.file("store"), old).unwrap();
    let mut s = k.open(&f).unwrap();
    add(&mut s, "2", "y");
    s.save(Save::Change).unwrap();
    drop(s);
    let dir = Dir::open(&f.0).unwrap();
    let mut s = Store::open_backup(&dir, &backup, k.unlock(PASSWORD)).unwrap();
    s.save(Save::Change).unwrap();
    drop((s, dir));
    drop(k.open(&f).unwrap());
    assert_eq!(names(&open_at(&f, 1, k.unlock(PASSWORD)).unwrap()), ["1", "2"]);
}

/// A newer version's file, and one this version only half understands, are kept
/// whole for that version, however many changes come after.
#[test]
fn a_newer_versions_file_is_kept() {
    let k = Keys::new();
    let f = with_versions(&k);
    let mut newer = fs::read(f.file("store")).unwrap();
    newer[8] ^= 0x40;
    fs::write(f.file("store"), &newer).unwrap();
    assert!(matches!(k.open(&f), Err(Error::TooNew)));
    let mut s = open_at(&f, 1, k.unlock(PASSWORD)).unwrap();
    for _ in 0..6 {
        s.save(Save::Change).unwrap();
    }
    assert_eq!(fs::read(f.file("store.newer")).unwrap(), newer);
    assert!(s.dir().older().len() == 3 && !f.file("store.refused").exists());
    // Another recovery key gives up older versions, and not that one.
    s.change_keys(PASSWORD, &k.account, Paper::New(&RecoveryKey::random().unwrap())).unwrap();
    assert!(f.file("store.newer").exists());

    // Only read: the same.
    let id = add(&mut s, "a", "x");
    s.set(&id, tag::MUST_KNOW | 50, b"?").unwrap();
    s.save(Save::Change).unwrap();
    let whole = fs::read(f.file("store")).unwrap();
    drop(s);
    let mut s = open_at(&f, 1, k.unlock(PASSWORD)).unwrap();
    s.save(Save::Change).unwrap();
    assert_eq!(fs::read(f.file("store.newer.2")).unwrap(), whole);
    // Where there is no room for one more, nothing is written.
    drop(s);
    for n in 3..=8 {
        fs::write(f.file(&format!("store.newer.{n}")), b"?").unwrap();
    }
    let mut now = fs::read(f.file("store")).unwrap();
    now[8] ^= 0x40;
    fs::write(f.file("store"), &now).unwrap();
    let mut s = open_at(&f, 1, k.unlock(PASSWORD)).unwrap();
    assert!(matches!(s.save(Save::Change), Err(Error::TooBig(_))));
    assert_eq!(fs::read(f.file("store")).unwrap(), now);
}

/// Begun anew where nothing opens: every file is put away whole, also where the
/// machine stops anywhere in it.
#[test]
fn a_store_begun_anew() {
    for stop in 0..40 {
        let k = Keys::new();
        let f = with_versions(&k);
        fs::write(f.file("store"), b"bad").unwrap();
        let files = || {
            let mut all: Vec<Vec<u8>> =
                fs::read_dir(&f.0).unwrap().map(|e| fs::read(e.unwrap().path()).unwrap()).collect();
            all.sort();
            all
        };
        let before: Vec<_> = files().into_iter().filter(|b| !b.is_empty()).collect();
        assert!(matches!(Store::begin(&f.0, LEAST, false), Err(Error::Exists)));
        let make = |stop| {
            let (dir, blank) = Store::begin(&f.0, LEAST, true)?;
            dir.stop_before.set(stop);
            Store::first(dir, blank.fill(PASSWORD, &k.account, &k.recovery)?)
        };
        let stopped = make(Some(stop)).is_err();
        assert!(before.iter().all(|b| files().contains(b)), "stopped at {stop}");
        // No room for the new one, or a disk that cannot be written: as it was.
        assert!(stop >= 6 || fs::read(f.file("store")).unwrap() == b"bad", "stopped at {stop}");
        if stopped {
            // Seen, or nothing is there to be seen: never a new one over it.
            make(None).unwrap();
            assert!(before.iter().all(|b| files().contains(b)), "after {stop}");
        }
        assert!(k.open(&f).unwrap().entries().is_empty());
        if !stopped {
            return;
        }
    }
    panic!("it never came to an end");
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
}

/// Nobody waits for a disk that does not answer. What was given up before it
/// changed anything is never written; what had begun is said not to be known.
#[test]
fn a_disk_that_does_not_answer() {
    use std::sync::Arc;
    let (f, k) = (Folder::new(), Keys::new());
    let again = || {
        loop {
            match k.open(&f) {
                Err(Error::Busy) => std::thread::sleep(std::time::Duration::from_millis(5)),
                s => break s.unwrap(),
            }
        }
    };
    let mut s = k.create(&f);
    let file = fs::read(f.file("store")).unwrap();
    let still = s.dir().still.clone();
    let held = still.lock().unwrap();
    s.set_waits(Arc::new(|_| false));
    let made = s.with(Save::Change, |s| s.add(kind::WEB));
    assert!(matches!(made, Err(Error::Hangs)) && s.entries().is_empty());
    // It is not asked again, and nobody waits for it again.
    assert!(matches!(s.save(Save::Use), Err(Error::Hangs)));
    let paper = RecoveryKey::random().unwrap();
    let fresh = s.blank().fill(PASSWORD, &k.account, &paper).unwrap();
    assert!(matches!(s.take(fresh), Err(Error::Hangs)));
    drop((held, s));
    let s = again();
    assert!(s.entries().is_empty() && fs::read(f.file("store")).unwrap() == file, "the thread went on");
    drop(s);

    let mut s = again();
    let at = f.file("store");
    // Given up as soon as the new file is in its place.
    s.set_waits(Arc::new(move |ended| {
        while fs::read(&at).is_ok_and(|b| b == file) {
            let mut p = PollFd { fd: ended, events: 1, revents: 0 };
            // SAFETY: one pollfd we own.
            if unsafe { poll(&mut p, 1, 0) } > 0 {
                // It may have been put there since it was looked at.
                return fs::read(&at).is_ok_and(|b| b == file);
            }
        }
        false
    }));
    let fresh = s.blank().fill(PASSWORD, &k.account, &paper).unwrap();
    assert!(matches!(s.take(fresh), Err(Error::NotKnown)));
    drop(s);
    drop(again());
    Store::open(&f.0, Unlock::Recovery(&paper)).unwrap();
}
