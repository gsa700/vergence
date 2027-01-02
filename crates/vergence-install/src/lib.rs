//! The installer's engine: puts the system of a live image onto a disk of this
//! computer. It has no window. The program that asks the person hands over a
//! finished [`plan::Plan`] and the passwords; this one checks the plan again,
//! looks at the disk itself, and does each step in order.
//!
//! What it holds to:
//!
//! - **Nothing is written before everything is known.** The plan, the disk, its
//!   size and the stick itself are checked first; an error up to there says
//!   that nothing was changed.
//! - **The disk stays the same disk.** It is opened once, checked by the
//!   kernel's own number for it, and the table is written through that open
//!   file (disk.rs). Every tool after that gets a partition by the number the
//!   table gave it, made at random for this one install (layout.rs).
//! - **The system comes from the image, not from the running session**, so an
//!   account, a password or a saved network of the live session is not there
//!   to be cleaned up. What the image itself has for the session is undone, and
//!   the result is looked over (check.rs) before the disk can start.
//! - **The disk starts only once everything is done**: the boot loader comes
//!   last, and until then the table calls the system "not finished".
//! - **A Windows on another disk starts as it did before** (windows.rs): nothing
//!   of it is written to or mounted, and its clock is kept as it has it.
//! - **A password is never in a file, an argument or a log.** They come in on
//!   standard input and go to the tools the same way (tools.rs).
//!
//! Start reading: vergence-dm's install/plan.rs, then steps.rs, which is the whole install in order.

pub mod check;
pub mod disk;
pub mod early;
pub mod layout;
mod progress;
mod radio;
pub mod source;
pub mod steps;
pub mod texts;
pub mod tools;
pub mod windows;

/// vdm reads the same plan before it asks the person anything.
pub use vergence_dm::install::plan;

/// A plan for the tests.
#[cfg(test)]
pub(crate) const PLAN: &str = "disk=vdb\nsequence=9\nbytes=25769803776\nencrypt=yes\nrecovery=yes\nuser=ada\n\
name=Ada Lovelace\nshell=zsh\ncomputer=engine\nzone=America/Chicago\nkeyboard=de\nnetworks=no\nwindows-menu=no\nwindows-first=no\n";

/// Why it stopped, in words for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrong {
    pub why: String,
    /// Whether the disk had been written to.
    pub begun: bool,
}

impl Wrong {
    pub fn before(why: impl Into<String>) -> Wrong {
        Wrong { why: why.into(), begun: false }
    }
}

impl std::fmt::Display for Wrong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let after = if self.begun {
            "What was on the disk is lost, and it does not start. Installing can be tried again from the beginning."
        } else {
            "Nothing was changed."
        };
        write!(f, "{}. {after}", self.why.trim_end_matches('.'))
    }
}
