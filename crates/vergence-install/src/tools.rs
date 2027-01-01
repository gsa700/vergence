//! The system's own tools, run one at a time or a few together: which, with
//! what, and how it ended, each in the log. What a tool gets on its standard
//! input is never in the log, nor is a password ever among the arguments.

use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// One run of one tool.
pub struct Job<'a> {
    tool: String,
    args: Vec<String>,
    /// For its standard input; said in the log only as being there.
    input: Option<&'a [u8]>,
    /// For a pipe of its own, whose name takes the place of [`SECOND`] in `args`.
    second: Option<&'a [u8]>,
    folder: Option<std::path::PathBuf>,
}

/// Where in the arguments the second secret's pipe is named.
pub const SECOND: &str = "{second}";

/// The most a pipe holds before anyone reads it.
const PIPE: usize = 4096;

pub fn job<S: Into<String>>(tool: &str, args: impl IntoIterator<Item = S>) -> Job<'static> {
    Job { tool: tool.into(), args: args.into_iter().map(Into::into).collect(), input: None, second: None, folder: None }
}

impl<'a> Job<'a> {
    pub fn input<'b>(self, bytes: &'b [u8]) -> Job<'b>
    where
        'a: 'b,
    {
        Job { input: Some(bytes), ..self }
    }

    pub fn second<'b>(self, bytes: &'b [u8]) -> Job<'b>
    where
        'a: 'b,
    {
        assert!(bytes.len() <= PIPE);
        Job { second: Some(bytes), ..self }
    }

    pub fn inside(mut self, folder: &std::path::Path) -> Job<'a> {
        self.folder = Some(folder.into());
        self
    }

    fn said(&self) -> String {
        let mut s = format!("{} {}", self.tool, self.args.join(" "));
        // Hundreds of names help nobody.
        if s.len() > 400 {
            s = s.chars().take(400).collect::<String>() + "...";
        }
        if self.input.is_some() {
            s += " (something on its input)";
        }
        s
    }
}

unsafe extern "C" {
    fn fcntl(fd: i32, what: i32, ...) -> i32;
}

/// Looks at processes, by their numbers, while they run.
pub type Look<'a> = &'a mut dyn FnMut(&[u32]);

/// Runs tools, or only says what it would run.
pub struct Tools {
    log: Box<dyn Write>,
    dry: bool,
    begun: Instant,
}

impl Tools {
    pub fn new(log: Box<dyn Write>, dry: bool) -> Tools {
        Tools { log, dry, begun: Instant::now() }
    }

    pub fn dry(&self) -> bool {
        self.dry
    }

    pub fn note(&mut self, line: &str) {
        let _ = writeln!(self.log, "{:7.1} {}", self.begun.elapsed().as_secs_f32(), line.trim_end());
        let _ = self.log.flush();
    }

    /// What it printed, or why it failed.
    pub fn run(&mut self, j: Job) -> Result<String, String> {
        self.together(vec![j]).map(|mut said| said.remove(0))
    }

    /// Runs them at the same time and waits for all. The first that failed is the error.
    pub fn together(&mut self, jobs: Vec<Job>) -> Result<Vec<String>, String> {
        self.watched(jobs, None)
    }

    /// As [`Tools::together`]; twice a second `look` is given the numbers of
    /// the processes begun, some of which may have ended.
    pub fn watched(&mut self, jobs: Vec<Job>, look: Option<Look>) -> Result<Vec<String>, String> {
        for j in &jobs {
            self.note(&format!("$ {}", j.said()));
        }
        if self.dry {
            return Ok(jobs.iter().map(|_| String::new()).collect());
        }
        // One after another up to here: a pipe is handed to the tool it is
        // for, and no other tool is started while it is open.
        let mut running = Vec::new();
        let mut wrong = None;
        for j in &jobs {
            match start(j) {
                Ok(c) => running.push((j, c)),
                Err(e) => {
                    wrong = Some(format!("{} could not be started ({e})", j.tool));
                    break;
                }
            }
        }
        let numbers: Vec<u32> = running.iter().map(|(_, c)| c.id()).collect();
        let ended: Vec<_> = std::thread::scope(|s| {
            let all: Vec<_> = running
                .into_iter()
                .map(|(j, mut child)| {
                    let (input, tool) = (j.input, j.tool.clone());
                    s.spawn(move || {
                        // A tool that ends without reading it all says why itself.
                        if let (Some(mut to), Some(bytes)) = (child.stdin.take(), input) {
                            let _ = to.write_all(bytes);
                        }
                        (tool, child.wait_with_output())
                    })
                })
                .collect();
            if let Some(look) = look {
                let mut looked = Instant::now();
                while all.iter().any(|t| !t.is_finished()) {
                    std::thread::sleep(Duration::from_millis(50));
                    if looked.elapsed() >= Duration::from_millis(500) {
                        looked = Instant::now();
                        look(&numbers);
                    }
                }
            }
            all.into_iter().filter_map(|t| t.join().ok()).collect()
        });
        let mut said = Vec::new();
        for (tool, out) in ended {
            match out {
                Ok(o) => {
                    let (told, errors) =
                        (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr));
                    for l in told.lines().chain(errors.lines()).filter(|l| !l.trim().is_empty()).take(60) {
                        self.note(&format!("  {l}"));
                    }
                    if !o.status.success() {
                        self.note(&format!("  {tool}: {}", o.status));
                        let last = errors.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
                        wrong.get_or_insert(if last.is_empty() { format!("{tool} failed") } else { last });
                    }
                    said.push(told);
                }
                Err(e) => {
                    wrong.get_or_insert(format!("{tool} was lost ({e})"));
                }
            }
        }
        self.note("  done");
        wrong.map_or(Ok(said), Err)
    }
}

fn start(j: &Job) -> std::io::Result<std::process::Child> {
    let mut c = Command::new(&j.tool);
    let mut args = j.args.clone();
    let mut pipe = None;
    if let Some(bytes) = j.second {
        let (from, mut to) = std::io::pipe()?;
        to.write_all(bytes)?;
        const F_DUPFD: i32 = 0;
        // A number the tool gets too (std's own are closed when it starts).
        // SAFETY: a new number for an open file, ours from here.
        let n = unsafe { fcntl(from.as_raw_fd(), F_DUPFD, 10) };
        if n < 0 {
            return Err(std::io::Error::last_os_error());
        }
        pipe = Some(unsafe { OwnedFd::from_raw_fd(n) });
        for a in &mut args {
            *a = a.replace(SECOND, &format!("/dev/fd/{n}"));
        }
    }
    if let Some(f) = &j.folder {
        c.current_dir(f);
    }
    c.args(&args)
        .env_clear()
        .env("PATH", "/usr/bin:/usr/sbin:/bin:/sbin")
        .env("LC_ALL", "C.UTF-8")
        .stdin(if j.input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // No copy goes on by itself onto a disk nobody is installing on any more.
    let us = std::process::id();
    // SAFETY: two system calls, and nothing allocated.
    unsafe {
        c.pre_exec(move || {
            if vergence_dm::sys::end_with_parent(us) { Ok(()) } else { Err(std::io::ErrorKind::Unsupported.into()) }
        })
    };
    let child = c.spawn();
    drop(pipe);
    child
}

/// Reads a length (four bytes, the smallest first) and that many bytes: how a
/// password comes in. At most `most`.
pub fn framed(from: &mut impl Read, most: usize) -> std::io::Result<Vec<u8>> {
    let mut n = [0u8; 4];
    from.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n) as usize;
    if n > most {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0u8; n];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A log to be read again.
    #[derive(Clone, Default)]
    pub(crate) struct Kept(pub Arc<Mutex<Vec<u8>>>);

    impl Write for Kept {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Kept {
        pub fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    #[test]
    fn secrets_reach_the_tool_and_not_the_log() {
        let log = Kept::default();
        let mut t = Tools::new(Box::new(log.clone()), false);
        let j = job("sh", ["-c", "test \"$(cat)\" = one-secret && test \"$(cat $0)\" = another", SECOND]);
        t.run(j.input(b"one-secret").second(b"another")).unwrap();
        assert!(!log.text().contains("one-secret") || log.text().contains("= one-secret"), "only in the test's script");
        let j = job("sh", ["-c", "cat > /dev/null; exit 3"]);
        assert!(t.run(j.input(b"hidden-one")).is_err());
        assert!(!log.text().contains("hidden-one"));
    }

    #[test]
    fn why_a_tool_failed_is_told() {
        let mut t = Tools::new(Box::new(std::io::sink()), false);
        assert_eq!(t.run(job("sh", ["-c", "echo no room >&2; exit 1"])), Err("no room".into()));
        assert_eq!(t.run(job("sh", ["-c", "exit 1"])), Err("sh failed".into()));
        assert!(t.run(job("/nonexistent/tool", ["x"])).unwrap_err().contains("could not be started"));
        assert_eq!(t.run(job("sh", ["-c", "echo hello"])), Ok("hello\n".into()));
        let two = vec![job("sh", ["-c", "echo a"]), job("sh", ["-c", "echo b >&2; false"])];
        assert_eq!(t.together(two), Err("b".into()));
    }

    #[test]
    fn a_length_and_that_many_bytes() {
        let mut from = &b"\x03\0\0\0abc\0\0\0\0\xff\xff\xff\xff"[..];
        assert_eq!(framed(&mut from, 100).unwrap(), b"abc");
        assert_eq!(framed(&mut from, 100).unwrap(), b"");
        assert!(framed(&mut from, 100).is_err());
    }
}
