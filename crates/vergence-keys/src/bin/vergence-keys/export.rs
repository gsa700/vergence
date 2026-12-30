//! Every entry written to a file the window handed over, once the person has
//! said yes.
//!
//! What is done with that file, even to look at it or to close it, is done on a
//! thread of its own: a file on a drive that does not answer would hold this
//! service up, and a lock has to be heard. A thread that waits for such a drive
//! cannot be ended, not even by a kill: at a lock what it writes from is wiped
//! under it, and it is left to wait.

use crate::clients::{What, refusal};
use crate::{PollFd, READ, Service};
use std::ffi::{c_int, c_void};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use vergence_dm::keys::window::FromService;
use vergence_dm::keys::{About, Purpose, Refusal};
use vergence_dm::secret::Wiping;
use vergence_dm::sys;
use vergence_keys::requests::To;
use vergence_keys::sheet::sheet;

/// Written between two looks at whether to stop.
const PIECE: usize = 64 << 10;

/// An open file from the window; closed on a thread of its own.
pub struct Handed(Option<File>);

impl From<OwnedFd> for Handed {
    fn from(fd: OwnedFd) -> Handed {
        Handed(Some(fd.into()))
    }
}

impl Handed {
    /// It was finished, and nobody waits for it any more.
    fn empty(mut self) {
        if let Some(f) = self.0.take() {
            let _ = std::thread::Builder::new().spawn(move || f.set_len(0));
        }
    }
}

impl Drop for Handed {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            let _ = std::thread::Builder::new().spawn(move || drop(f));
        }
    }
}

/// Every password in the clear. It can be wiped while the thread writes from it,
/// so to Rust it is memory that may change at any time.
struct Text(Box<[AtomicU8]>);

impl From<Wiping> for Text {
    fn from(b: Wiping) -> Text {
        Text(b.iter().map(|b| AtomicU8::new(*b)).collect())
    }
}

impl Text {
    fn wipe(&self) {
        self.0.iter().for_each(|b| b.store(0, SeqCst));
    }

    /// Writes a piece from there on, at the same place of the file.
    fn write_at(&self, f: &File, at: usize) -> io::Result<usize> {
        unsafe extern "C" {
            fn pwrite(fd: c_int, from: *const c_void, len: usize, at: i64) -> isize;
        }
        let piece = &self.0[at..self.0.len().min(at + PIECE)];
        // SAFETY: memory that lives across the call, read by the kernel alone.
        match unsafe { pwrite(f.as_raw_fd(), piece.as_ptr().cast(), piece.len(), at as i64) } {
            0 => Err(io::ErrorKind::WriteZero.into()),
            n if n > 0 => Ok(n as usize),
            _ => match io::Error::last_os_error() {
                e if e.kind() == io::ErrorKind::Interrupted => Ok(0),
                e => Err(e),
            },
        }
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// What the thread is at.
enum Step {
    Look,
    Write { entries: u32, partly: u32 },
}

pub struct Work {
    /// Who waits for it; None once nobody does.
    to: Option<To>,
    process: Option<u32>,
    step: Step,
    stop: Arc<AtomicBool>,
    result: Receiver<(Handed, io::Result<()>)>,
    /// Ends when the thread does, however it does.
    ended: io::PipeReader,
    bytes: Option<Arc<Text>>,
}

impl Work {
    pub fn fd(&self) -> RawFd {
        self.ended.as_raw_fd()
    }
}

/// A new file of the person's that nobody else can read, under one name, to be written.
fn fit(f: &File, len: u64) -> io::Result<()> {
    unsafe extern "C" {
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    }
    const GET_FLAGS: c_int = 3;
    let m = f.metadata()?;
    // SAFETY: plain numbers and an open file.
    let writes = matches!(unsafe { fcntl(f.as_raw_fd(), GET_FLAGS) } & 3, 1 | 2);
    let own = m.is_file() && m.uid() == sys::euid() && m.nlink() == 1 && m.mode() & 0o077 == 0;
    if writes && own && m.len() == len { Ok(()) } else { Err(io::Error::other("not a file to export to")) }
}

fn write(f: &File, bytes: &Text, stop: &AtomicBool) -> io::Result<()> {
    // Again: the prompt was there for a while.
    fit(f, 0)?;
    let done = (|| {
        let mut at = 0;
        while at < bytes.0.len() {
            if stop.load(SeqCst) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            at += bytes.write_at(f, at)?;
        }
        f.sync_all()?;
        fit(f, bytes.0.len() as u64)?;
        if stop.load(SeqCst) { Err(io::ErrorKind::Interrupted.into()) } else { Ok(()) }
    })();
    if done.is_err()
        && let Err(e) = f.set_len(0).and_then(|()| f.sync_all())
    {
        eprintln!("vergence-keys: a file that was not finished could not be emptied: {e}");
    }
    done
}

impl Service {
    pub fn ask_export(&mut self, to: To, process: Option<u32>, file: Handed) -> Result<Option<FromService>, Refusal> {
        self.open_store()?;
        self.begin_export(to, process, file, Step::Look, None)?;
        Ok(None)
    }

    fn begin_export(
        &mut self,
        to: To,
        process: Option<u32>,
        file: Handed,
        step: Step,
        bytes: Option<Wiping>,
    ) -> Result<(), Refusal> {
        if self.export.is_some() {
            return Err(Refusal::Busy);
        }
        let (tell, result) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let bytes = bytes.map(|b| Arc::new(Text::from(b)));
        let ours = bytes.clone();
        let started = io::pipe().and_then(|(ended, end)| {
            std::thread::Builder::new()
                .spawn(move || {
                    let _end = end;
                    let done = match (&file.0, &bytes) {
                        (Some(f), Some(b)) => write(f, b, &stopped),
                        (Some(f), None) => fit(f, 0),
                        (None, _) => Err(io::ErrorKind::NotFound.into()),
                    };
                    let _ = tell.send((file, done));
                })
                .map(|_| ended)
        });
        let ended = started.map_err(|e| refusal(&e.into()))?;
        self.export = Some(Work { to: Some(to), process, step, stop, result, ended, bytes: ours });
        Ok(())
    }

    /// The person said yes.
    pub fn export_granted(&mut self, to: To, file: Handed, counter: u64) -> Result<(), Refusal> {
        let store = self.open_store()?;
        // The prompt said how many: these, and no others.
        if store.counter() != counter {
            return Err(Refusal::Gone);
        }
        let all = sheet(store).map_err(|e| refusal(&e))?;
        let step = Step::Write { entries: all.entries, partly: all.partly };
        self.begin_export(to, None, file, step, Some(all.bytes))
    }

    pub fn end_export(&mut self) {
        let Some(w) = &self.export else { return };
        let result = match w.result.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Disconnected) => None,
            Err(TryRecvError::Empty) => return,
        };
        let Some(w) = self.export.take() else { return };
        if w.to.is_none() {
            // Stopped just as it ended.
            if let (Some((file, Ok(()))), Step::Write { .. }) = (result, w.step) {
                file.empty();
            }
        } else if let Some(to) = w.to {
            let answer = match (result, w.step) {
                (Some((file, Ok(()))), Step::Look) => self.want_export(to, w.process, file),
                (Some((_, Ok(()))), Step::Write { entries, partly }) => {
                    Ok(Some(FromService::Exported { entries, partly }))
                }
                (Some((_, Err(e))), _) => Err(refusal(&e.into())),
                (None, _) => Err(Refusal::Trouble),
            };
            match answer {
                Ok(Some(m)) => self.answer(to, &m),
                Ok(None) => {}
                Err(why) => self.answer(to, &FromService::Refused { why, wait: 0 }),
            }
        }
    }

    fn want_export(&mut self, to: To, process: Option<u32>, file: Handed) -> Result<Option<FromService>, Refusal> {
        let store = self.open_store()?;
        let (count, counter) = (store.entries().len() as u32, store.counter());
        if count == 0 {
            return Err(Refusal::Gone);
        }
        let about = About { count, ..About::default() };
        self.want(to, process, Purpose::Export, about, What::Export { file, counter }, crate::clients::REQUEST)
    }

    /// This process ends: a file that is being written is emptied first, if its
    /// drive does that within the time vdm gives.
    pub fn leave_export(&mut self) {
        unsafe extern "C" {
            fn poll(fds: *mut PollFd, n: u64, timeout: c_int) -> c_int;
        }
        let Some(w) = self.export.take() else { return };
        let mut end = PollFd { fd: w.fd(), events: READ, revents: 0 };
        // SAFETY: one pollfd we own.
        unsafe { poll(&mut end, 1, 1500) };
        if let (Ok((Handed(Some(f)), Ok(()))), Step::Write { .. }) = (&w.result.try_recv(), &w.step) {
            let _ = f.set_len(0);
        }
    }

    /// Nobody waits for it any more: what is written of it is taken back.
    pub fn stop_export(&mut self, client: Option<u64>, why: Refusal) {
        let Some(w) = &mut self.export else { return };
        if let Some(to) = w.to.take_if(|to| client.is_none_or(|c| c == to.client)) {
            // In this order: what is written of a wiped text is taken back.
            w.stop.store(true, SeqCst);
            w.bytes.take().iter().for_each(|b| b.wipe());
            self.answer(to, &FromService::Refused { why, wait: 0 });
        }
    }
}
