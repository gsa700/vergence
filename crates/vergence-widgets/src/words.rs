//! What went wrong, in words a person reads: no error codes, no "os error
//! 2". One way for every app, so the same failure reads the same anywhere.

/// Why a file or folder could not be used, from the system's error.
pub fn io_problem(e: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::NotFound => "It is not there any more.".into(),
        K::PermissionDenied => "You may not read it.".into(),
        K::IsADirectory => "It is a folder.".into(),
        K::NotADirectory => "A part of its path is a file, not a folder.".into(),
        K::StorageFull => "The disk is full.".into(),
        K::ReadOnlyFilesystem => "The disk it is on can only be read.".into(),
        K::TimedOut => "It took too long to answer.".into(),
        K::UnexpectedEof | K::InvalidData => "It is damaged or not what its name says.".into(),
        K::Interrupted | K::WouldBlock => "It was busy; try again.".into(),
        _ => {
            // Anything else: the system's words, without the code after them.
            let s = e.to_string();
            let s = s.split(" (os error").next().unwrap_or(&s).trim().to_string();
            let mut c = s.chars();
            match c.next() {
                Some(f) => format!("{}{}.", f.to_uppercase(), c.as_str().trim_end_matches('.')),
                None => "Something went wrong.".into(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};

    #[test]
    fn no_codes_in_the_words() {
        let missing = std::fs::read("/nonexistent/vergence-words-test").unwrap_err();
        assert_eq!(io_problem(&missing), "It is not there any more.");
        assert_eq!(io_problem(&Error::from_raw_os_error(5)), "Input/output error.");
        assert!(!io_problem(&Error::other("odd thing")).contains("os error"));
        assert_eq!(io_problem(&Error::from(ErrorKind::PermissionDenied)), "You may not read it.");
    }
}
