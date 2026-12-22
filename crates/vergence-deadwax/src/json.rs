//! What a release answer needs beyond [`vergence_http::json`].
//!
//! That reader is the workspace's JSON for untrusted answers: one value,
//! a depth limit, an error instead of a panic. This file does not grow a
//! second parser. It refuses a body over [`MAX_BYTES`] before that reader
//! walks it, and it reads a length the way MusicBrainz writes one: a whole
//! number, not a numeric string.

pub use vergence_http::json::Value as Json;

/// Eight mebibytes. Saved release answers run past a megabyte, and a larger
/// box set should still be read. Anything over this is refused first.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;

/// Reads one JSON value. A body over [`MAX_BYTES`] is refused before it is
/// walked.
pub fn parse(text: &str) -> Result<Json, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("JSON is {} bytes, over the {MAX_BYTES} byte bound", text.len()));
    }
    vergence_http::json::parse(text.as_bytes()).map_err(|e| e.0)
}

/// The lookups a release uses. A number kept as text is not an integer: a
/// track length is a JSON number, and a string would be a different length.
pub trait JsonRead {
    fn as_str(&self) -> Option<&str>;
    fn as_array(&self) -> Option<&[Json]>;
    fn as_i32(&self) -> Option<i32>;
    fn is_object(&self) -> bool;
}

impl JsonRead for Json {
    fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(text) => Some(text),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    fn as_i32(&self) -> Option<i32> {
        match self {
            Json::Number(n)
                if n.is_finite() && n.fract() == 0.0 && *n >= f64::from(i32::MIN) && *n <= f64::from(i32::MAX) =>
            {
                Some(*n as i32)
            }
            _ => None,
        }
    }

    fn is_object(&self) -> bool {
        matches!(self, Json::Object(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_integer_length_survives() {
        let value = parse(r#"{"length":254866}"#).unwrap();
        assert_eq!(value.get("length").and_then(JsonRead::as_i32), Some(254866));
    }

    #[test]
    fn a_fraction_is_not_an_integer_length() {
        let value = parse("254866.5").unwrap();
        assert_eq!(value.as_i32(), None);
    }

    #[test]
    fn a_numeric_string_is_not_an_integer_length() {
        let value = parse(r#""254866""#).unwrap();
        assert_eq!(value.as_i32(), None);
    }

    #[test]
    fn a_body_over_the_bound_is_refused() {
        let big = " ".repeat(MAX_BYTES + 1);
        assert!(parse(&big).is_err());
    }
}
