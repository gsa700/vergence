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
    assert_eq!(Store::older_in(&f.0).unwrap().iter().map(|v| v.0).collect::<Vec<_>>(), [1, 2, 3]);
    for (version, count) in [(1, 3), (2, 2), (3, 1)] {
        let s = Store::open_older(&f.0, version, k.unlock(PASSWORD)).unwrap();
        assert_eq!((names(&s).len(), s.counter()), (count, counter), "version {version}");
    }
    // Put back: the counter goes on, and what was there is an older version.
    let mut s = Store::open_older(&f.0, 3, k.unlock(PASSWORD)).unwrap();
    s.save(Save::Change).unwrap();
    drop(s);
    let s = k.open(&f).unwrap();
    assert_eq!((names(&s), s.counter()), (vec!["1"], counter + 1));
    drop(s);
    assert_eq!(names(&Store::open_older(&f.0, 1, k.unlock(PASSWORD)).unwrap()), ["1", "2", "3", "4"]);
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
    (0..=REFUSED).filter_map(read).collect()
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
        let mut s = Store::open_older(&f.0, version, Unlock::Recovery(&k.recovery)).unwrap();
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
            let version = contents(&f, &k).iter().skip(1).position(String::is_empty).unwrap();
            let version = Store::older_in(&f.0).unwrap()[version].0;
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
            for v in 1..=REFUSED {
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
    let mut s = Store::open_older(&f.0, 3, k.unlock(PASSWORD)).unwrap();
    assert!(matches!(s.change_keys(b"x", &k.account, Paper::Same(&k.recovery)), Err(Error::NotSaved)));
    s.save(Save::Use).unwrap();
    drop(s);
    let newer = contents(&f, &k).len();
    drop(k.open(&f).unwrap());
    assert_eq!(contents(&f, &k).len(), newer, "opening it removed nothing");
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
    let mut s = Store::open_older(&f.0, 2, k.unlock(PASSWORD)).unwrap();
    s.save(Save::Change).unwrap();
    s.save(Save::Change).unwrap();
    assert_eq!(s.older().len(), 3);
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
    Store::open_older(&f.0, 1, k.unlock(PASSWORD)).unwrap().save(Save::Change).unwrap();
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
