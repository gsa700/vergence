// Privacy > Remote: SSH, which Vergence Remote goes through.
//
// The system's SSH server is turned on and off by vdm, for an administrator at
// the elevation prompt (vergence-dm's ssh_server.rs); this page asks. Which
// keys are let in to the person's account is a file of their own,
// ~/.ssh/authorized_keys: read and written here, as they are. Lines this page
// does not know are left as they stand, and a key's options with it.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use vergence_dm::ssh_server::{Change, State};

use super::vpn::sentence;
use super::*;

/// The longest file of keys read, and the longest key taken.
const FILE_MOST: u64 = 1 << 20;
const KEY_MOST: usize = 16 * 1024;

#[derive(Default)]
pub struct Ssh {
    /// Read from vdm; None until it has answered.
    state: Option<Result<State, String>>,
    keys: Vec<Key>,
    /// Asked of vdm and not answered yet.
    busy: bool,
    typed: String,
    said: String,
}

#[derive(Clone, Debug)]
pub enum SshMsg {
    Read(Result<State, String>),
    Set(Change),
    Done(Result<String, String>),
    Typed(String),
    Add,
    /// The file dialog (main.rs opens it), and the file chosen there.
    Choose,
    Picked(PathBuf),
    /// A key no longer let in, by its line.
    Remove(String),
}

/// One key of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The whole line.
    line: String,
    blob: Vec<u8>,
    kind: String,
    /// What its owner called it: most often who and where it was made.
    name: String,
}

impl Key {
    /// As ssh-keygen and ssh themselves show it.
    fn fingerprint(&self) -> String {
        format!("SHA256:{}", base64(&vergence_types::sha256::sha256(&self.blob)))
    }
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Without the padding.
fn base64(data: &[u8]) -> String {
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = c.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        for i in 0..=c.len() {
            out.push(DIGITS[(n >> (18 - 6 * i)) as usize & 63] as char);
        }
    }
    out
}

fn unbase64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::new();
    for c in text.chunks(4) {
        let mut n = 0u32;
        for d in c {
            n = n << 6 | DIGITS.iter().position(|x| x == d)? as u32;
        }
        let bytes = (n << (6 * (4 - c.len()))).to_be_bytes();
        out.extend_from_slice(&bytes[1..c.len()]);
    }
    (text.len() % 4 != 1).then_some(out)
}

/// Two words of a line that are a key: what kind, and the key, which begins
/// with its kind again.
fn key_words(kind: &str, data: &str) -> Option<Vec<u8>> {
    let known = ["ssh-", "ecdsa-", "sk-"].iter().any(|k| kind.starts_with(k)) && !kind.contains("-cert-");
    let blob = unbase64(data).filter(|_| known)?;
    let long = u32::from_be_bytes(blob.get(..4)?.try_into().ok()?) as usize;
    (blob.get(4..)?.get(..long)? == kind.as_bytes() && blob.len() > 4 + long).then_some(blob)
}

/// A line of the file, where it is a key. Options may stand before it.
fn key(line: &str) -> Option<Key> {
    let line = line.trim();
    if line.starts_with('#') {
        return None;
    }
    let words: Vec<&str> = line.split_ascii_whitespace().collect();
    let (at, blob) = (0..words.len().saturating_sub(1)).find_map(|i| Some((i, key_words(words[i], words[i + 1])?)))?;
    let name: String = words[at + 2..].join(" ").chars().filter(|c| !c.is_control()).take(80).collect();
    Some(Key { line: line.to_string(), blob, kind: words[at].to_string(), name })
}

/// What a person pasted, or a file held: one key to let in, or why not.
fn given(text: &str) -> Result<Key, String> {
    if text.contains("PRIVATE KEY") {
        return Err("that is a private key, which never leaves the computer it was made on. \
                    The one to add is in the file beside it that ends in .pub"
            .into());
    }
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    let line = lines.next().ok_or("there is no key in it")?;
    if lines.next().is_some() {
        return Err("it holds more than one line; add one key at a time".into());
    }
    // Options would let it do other things than connect: for who writes the
    // file by hand.
    key(line)
        .filter(|k| line.starts_with(&k.kind) && line.len() <= KEY_MOST && !line.contains(char::is_control))
        .ok_or_else(|| "it is not an SSH public key: one line that begins with ssh-ed25519 or another kind".into())
}

fn file() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".ssh/authorized_keys"))
}

fn read(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut text = String::new();
    match std::fs::File::open(path) {
        Ok(f) => f.take(FILE_MOST + 1).read_to_string(&mut text).map_err(|e| e.to_string())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(text),
        Err(e) => return Err(e.to_string()),
    };
    if text.len() as u64 > FILE_MOST { Err("the file is too large".into()) } else { Ok(text) }
}

fn keys(text: &str) -> Vec<Key> {
    text.lines().filter_map(key).collect()
}

fn with(text: &str, k: &Key) -> Result<String, String> {
    if keys(text).iter().any(|have| have.blob == k.blob) {
        return Err("that key is let in already".into());
    }
    let end = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
    Ok(format!("{text}{end}{}\n", k.line))
}

/// Every line but the ones that are this key.
fn without(text: &str, line: &str) -> String {
    text.split_inclusive('\n').filter(|l| l.trim() != line).collect()
}

/// In one step, and for its owner alone: sshd takes no other. Where it is a
/// link, what it leads to.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(d) = path.parent().filter(|d| !d.exists()) {
        std::fs::DirBuilder::new().mode(0o700).create(d)?;
    }
    let beside = path.with_extension(format!("vergence-{}", std::process::id()));
    let done = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&beside)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&beside, &path)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    done
}

/// A test's: the answer vdm would give, from a file; a change is written there.
fn tried() -> Option<PathBuf> {
    std::env::var_os("VERGENCE_SSH_TRIED").map(PathBuf::from)
}

fn state_now() -> Result<State, String> {
    match tried() {
        Some(f) => std::fs::read_to_string(f)
            .map_err(|e| e.to_string())
            .and_then(|t| State::from_words(&t).ok_or_else(|| t.trim().to_string())),
        None => vergence_dm::ssh_server::state(),
    }
}

fn set_now(c: Change) -> Result<String, String> {
    let Some(f) = tried() else { return vergence_dm::elevate::request(&["ssh-server.set", c.word()]) };
    let to = match c {
        Change::Off => "off",
        Change::On | Change::Passwords(false) => "on keys",
        Change::Passwords(true) => "on passwords",
    };
    std::fs::write(f, to).map(|()| "only tried out".into()).map_err(|e| e.to_string())
}

impl App {
    pub fn ssh_read(&mut self) {
        match file().ok_or("no home folder".to_string()).and_then(|f| read(&f)) {
            Ok(text) => self.ssh.keys = keys(&text),
            Err(why) => self.ssh.said = format!("Your keys could not be read: {why}."),
        }
        let mail = self.mail.clone();
        let _ = std::thread::Builder::new().name("ssh".into()).spawn(move || {
            mail.send(Message::Ssh(SshMsg::Read(state_now())));
        });
    }

    /// Another page: what was said and typed is over.
    pub fn ssh_close(&mut self) {
        self.ssh.said.clear();
        self.ssh.typed.clear();
    }

    /// The file dialog for a key (from update, which has the window).
    pub fn ssh_choose(&mut self, window: &mut Window) {
        use vergence_widgets::filedialog::{FileDialog, Filter};
        let mail = self.mail.clone();
        let d = FileDialog::open(&self.app_id(), "Add a key", self.theme(), move |paths| {
            if let Some(p) = paths.into_iter().next() {
                mail.send(Message::Ssh(SshMsg::Picked(p)));
            }
        })
        .accept("Add")
        .filters(vec![Filter::new("Public keys (.pub)", &["*.pub"]), Filter::new("All files", &[])]);
        window.open_window(vergence_widgets::window(d));
    }

    fn ssh_keys_change(&mut self, to: impl FnOnce(&str) -> Result<String, String>, said: &str) -> bool {
        let done = file().ok_or("no home folder".to_string()).and_then(|f| {
            // As it is now: another program may have written to it.
            let text = to(&read(&f)?)?;
            write(&f, &text).map_err(|e| e.to_string())?;
            Ok(text)
        });
        match done {
            Ok(text) => {
                self.ssh.keys = keys(&text);
                self.ssh.said = said.into();
                true
            }
            Err(why) => {
                self.ssh.said = format!("Not done: {why}.");
                false
            }
        }
    }

    fn ssh_let_in(&mut self, text: &str) -> bool {
        self.ssh_keys_change(|have| with(have, &given(text)?), "The key is added.")
    }

    pub fn ssh_handle(&mut self, m: SshMsg) {
        match m {
            SshMsg::Read(state) => self.ssh.state = Some(state),
            SshMsg::Set(c) => {
                if std::mem::replace(&mut self.ssh.busy, true) {
                    return;
                }
                self.ssh.said = "Waiting for your answer at the prompt\u{2026}".into();
                let mail = self.mail.clone();
                let _ = std::thread::Builder::new().name("elevate".into()).spawn(move || {
                    mail.send(Message::Ssh(SshMsg::Done(set_now(c))));
                });
            }
            SshMsg::Done(done) => {
                self.ssh.busy = false;
                self.ssh.said = match done {
                    Ok(_) => String::new(),
                    Err(why) => format!("Not changed: {why}."),
                };
                self.ssh_read();
            }
            SshMsg::Typed(t) => self.ssh.typed = t,
            SshMsg::Add => {
                let typed = std::mem::take(&mut self.ssh.typed);
                if !self.ssh_let_in(&typed) {
                    self.ssh.typed = typed;
                }
            }
            SshMsg::Choose => {}
            SshMsg::Picked(path) => match read(&path) {
                Ok(text) => {
                    self.ssh_let_in(&text);
                }
                Err(why) => self.ssh.said = format!("Not done: the file could not be read ({why})."),
            },
            SshMsg::Remove(line) => {
                self.ssh_keys_change(|have| Ok(without(have, &line)), "The key is no longer let in.");
            }
        }
    }

    /// Whether Vergence Remote, turned on, can be reached.
    pub fn ssh_is_off(&self) -> bool {
        matches!(self.ssh.state, Some(Ok(State::Off | State::None)))
    }

    /// The page's groups of SSH.
    pub fn ssh_groups(&self) -> Vec<Element<Message>> {
        let s = &self.ssh;
        let small = |text: &str, m: SshMsg, name: String| -> Element<Message> {
            button(label(text).size(12.0)).padding(Padding::hv(4.0, 12.0)).on_press(Message::Ssh(m)).name(&name)
        };
        let elsewhere = desk::over_remote();
        let (on, passwords) = match &s.state {
            Some(Ok(State::On { passwords })) => (true, *passwords),
            _ => (false, None),
        };
        let cannot = match &s.state {
            None => Some("Looking\u{2026}".to_string()),
            Some(Ok(State::None)) => {
                Some("No SSH server that Vergence can start is installed on this computer.".to_string())
            }
            // A vdm still running from before the update does not know the question.
            Some(Err(why)) if why == "not understood" => {
                Some("Restart the computer to finish the update; then SSH can be turned on here.".to_string())
            }
            Some(Err(why)) => Some(sentence(&format!("it could not be found out: {why}"))),
            Some(Ok(_)) if elsewhere => Some(desk::ONLY_THERE.to_string()),
            Some(Ok(_)) => None,
        };
        let says = cannot.clone().unwrap_or_else(|| match (on, passwords) {
            (false, _) => "Off: no other computer can connect.".into(),
            (true, Some(false)) if s.keys.is_empty() => {
                "On, but no key is let in to your account yet, so you cannot connect to it. Add one below.".into()
            }
            (true, Some(true)) => "On: a computer with one of the keys below can connect, and so can anyone who knows \
                                   an account's password."
                .into(),
            (true, _) => "On: a computer with one of the keys below can connect to your account.".into(),
        });
        let free = cannot.is_none() && !s.busy;
        let one = |on: bool, name: &str, free: bool, to: fn(bool) -> Change| {
            let sw = switch(on, move |on| Message::Ssh(SshMsg::Set(to(on)))).name(name);
            if free { sw } else { sw.disabled() }
        };
        let mut groups = vec![self.group(
            Some("SSH"),
            vec![
                setting(
                    "Allow SSH connections",
                    &says,
                    one(on, "Allow SSH connections", free, |on| if on { Change::On } else { Change::Off }),
                ),
                setting(
                    "Also allow passwords",
                    "Whoever reaches this computer over the network can try to guess one. Leave it off unless a \
                     computer without a key has to connect.",
                    one(passwords == Some(true), "Also allow passwords", free && on, Change::Passwords),
                ),
            ],
        )];
        let mut rows: Vec<Element<Message>> = s
            .keys
            .iter()
            .map(|k| {
                let name = if k.name.is_empty() { "A key without a name" } else { &k.name };
                let what = format!("{}, {}", k.kind, k.fingerprint());
                setting(name, &what, small("Remove", SshMsg::Remove(k.line.clone()), format!("Remove {name}")))
            })
            .collect();
        if rows.is_empty() {
            rows.push(setting(
                "No key yet",
                "A key is made on the other computer, with ssh-keygen in its terminal. What belongs here is the line \
                 in its file that ends in .pub, in the folder .ssh there.",
                space(),
            ));
        }
        let typed = !s.typed.trim().is_empty();
        rows.push(
            panel(
                row(vec![
                    field(&s.typed, |t| Message::Ssh(SshMsg::Typed(t)))
                        .placeholder("Paste a public key: ssh-ed25519 AAAA\u{2026}")
                        .on_submit(Message::Ssh(SshMsg::Add))
                        .width(Length::FILL)
                        .name("Public key"),
                    button(label("Add").size(12.0))
                        .padding(Padding::hv(4.0, 14.0))
                        .on_press_if(typed, Message::Ssh(SshMsg::Add))
                        .name("Add the key"),
                    small("From a file\u{2026}", SshMsg::Choose, "Add a key from a file".into()),
                ])
                .spacing(8.0)
                .align(Align::Center)
                .width(Length::FILL),
            )
            .padding(Padding::hv(8.0, 12.0))
            .width(Length::FILL),
        );
        groups.push(self.group(Some("Keys let in to your account"), rows));
        if !s.said.is_empty() {
            groups.push(label(s.said.clone()).size(12.0));
        }
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made for this test; its private half is thrown away.
    const ED: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBkk7UqX9dxxLIZnSv/01jkLwJ3XTgnUKJRroGreEV8V ada@desk";

    #[test]
    fn base64_there_and_back() {
        for (b, t) in [(&b""[..], ""), (b"f", "Zg"), (b"fo", "Zm8"), (b"foo", "Zm9v"), (b"foob", "Zm9vYg")] {
            assert_eq!((base64(b).as_str(), unbase64(t).as_deref()), (t, Some(b)));
        }
        assert_eq!(unbase64("Zg==").as_deref(), Some(&b"f"[..]));
        assert!(unbase64("Z").is_none() && unbase64("Z g").is_none());
    }

    #[test]
    fn a_key_and_what_is_none() {
        let k = given(&format!("\n{ED}\n")).unwrap();
        assert_eq!((k.kind.as_str(), k.name.as_str()), ("ssh-ed25519", "ada@desk"));
        assert_eq!(k.fingerprint(), "SHA256:NQUr31gAI5nzrkLAd5XBt22iEKdpgkrsucX9Y0ILeLA");
        assert!(given("-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n").unwrap_err().contains("private"));
        for bad in [
            "",
            "hello",
            "ssh-ed25519",
            "ssh-ed25519 AAAA",
            "ssh-rsa AAAAC3NzaC1lZDI1NTE5AAAAIA",
            &format!("{ED}\n{ED}"),
            &format!("command=\"sh\" {ED}"),
            &ED.replace("ssh-ed25519 ", "ssh-rsa "),
        ] {
            assert!(given(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_file_keeps_what_is_not_ours() {
        let k = given(ED).unwrap();
        let had = "# mine\nfrom=\"10.0.0.0/8\",command=\"a b\" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGdO73uk0boUO7dgc7Y/MySAT7gHU0tsd7SWRIrN+wFE old laptop\nnonsense";
        let now = with(had, &k).unwrap();
        assert_eq!(now, format!("{had}\n{ED}\n"));
        let all = keys(&now);
        assert_eq!(all.iter().map(|k| k.name.as_str()).collect::<Vec<_>>(), ["old laptop", "ada@desk"]);
        // The same key under another name is the same key.
        assert!(with(&now, &given(&ED.replace("ada", "bob")).unwrap()).is_err());
        assert_eq!(without(&now, &all[1].line), format!("{had}\n"));
        assert_eq!(without(&now, &all[0].line), format!("# mine\nnonsense\n{ED}\n"));
    }

    #[test]
    fn the_file_is_its_owners_alone() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("settings-ssh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join(".ssh/authorized_keys");
        assert_eq!(read(&f).unwrap(), "");
        write(&f, "one\n").unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&f), mode(f.parent().unwrap())), (0o600, 0o700));
        // A link stays one.
        let link = d.join("link");
        std::os::unix::fs::symlink(&f, &link).unwrap();
        write(&link, "two\n").unwrap();
        assert!(link.is_symlink() && read(&f).unwrap() == "two\n");
        assert_eq!(std::fs::read_dir(f.parent().unwrap()).unwrap().count(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
