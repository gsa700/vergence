//! A JSON reader for a saved MusicBrainz answer.
//!
//! The workspace has no `serde_json`. This is the same shape of parser the
//! agent interface uses: one value, UTF-8, escapes including a `\u` surrogate
//! pair. A release answer is data from outside, so a body over [`MAX_BYTES`]
//! is refused before it is walked. Lengths and positions are integers well
//! under 2^53, which is the range where an `f64` still holds an integer
//! exactly.

/// Two mebibytes. The saved answers this crate is checked against are a few
/// hundred kilobytes; anything larger is not a release we will tag from.
pub const MAX_BYTES: usize = 2 * 1024 * 1024;

const DEPTH_MAX: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields.iter().find(|(name, _)| name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Json::Object(_))
    }

    /// An integer in the `i32` range. A fractional number is not one: a track
    /// length is a whole number of milliseconds, and a fraction would be a
    /// different length.
    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Json::Number(n)
                if n.is_finite() && n.fract() == 0.0 && *n >= f64::from(i32::MIN) && *n <= f64::from(i32::MAX) =>
            {
                Some(*n as i32)
            }
            _ => None,
        }
    }
}

pub fn parse(text: &str) -> Result<Json, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("JSON is {} bytes, over the {MAX_BYTES} byte bound", text.len()));
    }
    let mut parser = Parser { bytes: text.as_bytes(), index: 0 };
    let value = parser.value(0)?;
    parser.skip_ws();
    if parser.index != parser.bytes.len() {
        return Err("more after the value".into());
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl Parser<'_> {
    fn skip_ws(&mut self) {
        while self.index < self.bytes.len() && matches!(self.bytes[self.index], b' ' | b'\t' | b'\n' | b'\r') {
            self.index += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > DEPTH_MAX {
            return Err("nested too deep".into());
        }
        self.skip_ws();
        match self.bytes.get(self.index) {
            None => Err("ended early".into()),
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(Json::String),
            Some(b't') if self.bytes[self.index..].starts_with(b"true") => {
                self.index += 4;
                Ok(Json::Bool(true))
            }
            Some(b'f') if self.bytes[self.index..].starts_with(b"false") => {
                self.index += 5;
                Ok(Json::Bool(false))
            }
            Some(b'n') if self.bytes[self.index..].starts_with(b"null") => {
                self.index += 4;
                Ok(Json::Null)
            }
            Some(c) if *c == b'-' || c.is_ascii_digit() => self.number(),
            Some(_) => Err("unexpected character".into()),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json, String> {
        self.index += 1;
        let mut fields = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.index) == Some(&b'}') {
            self.index += 1;
            return Ok(Json::Object(fields));
        }
        loop {
            self.skip_ws();
            let key = match self.value(depth + 1)? {
                Json::String(key) => key,
                _ => return Err("a key is a string".into()),
            };
            self.skip_ws();
            if self.bytes.get(self.index) != Some(&b':') {
                return Err("expected :".into());
            }
            self.index += 1;
            fields.push((key, self.value(depth + 1)?));
            self.skip_ws();
            match self.bytes.get(self.index) {
                Some(b',') => self.index += 1,
                Some(b'}') => {
                    self.index += 1;
                    return Ok(Json::Object(fields));
                }
                _ => return Err("expected , or }".into()),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Json, String> {
        self.index += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.index) == Some(&b']') {
            self.index += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.skip_ws();
            match self.bytes.get(self.index) {
                Some(b',') => self.index += 1,
                Some(b']') => {
                    self.index += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err("expected , or ]".into()),
            }
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.index;
        while self.index < self.bytes.len()
            && matches!(self.bytes[self.index], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        {
            self.index += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.index]).map_err(|_| "a bad number")?;
        text.parse().map(Json::Number).map_err(|_| "a bad number".into())
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let digits = self.bytes.get(self.index..self.index + 4).ok_or("a short \\u")?;
        self.index += 4;
        u32::from_str_radix(std::str::from_utf8(digits).map_err(|_| "a bad \\u")?, 16).map_err(|_| "a bad \\u".into())
    }

    fn string(&mut self) -> Result<String, String> {
        self.index += 1;
        let mut out = String::new();
        loop {
            let start = self.index;
            while self.index < self.bytes.len() && self.bytes[self.index] != b'"' && self.bytes[self.index] != b'\\' {
                if self.bytes[self.index] < 0x20 {
                    return Err("a control character in a string".into());
                }
                self.index += 1;
            }
            out.push_str(std::str::from_utf8(&self.bytes[start..self.index]).map_err(|_| "not UTF-8")?);
            match self.bytes.get(self.index) {
                None => return Err("a string not ended".into()),
                Some(b'"') => {
                    self.index += 1;
                    return Ok(out);
                }
                _ => {
                    self.index += 1;
                    let escaped = *self.bytes.get(self.index).ok_or("a string not ended")?;
                    self.index += 1;
                    match escaped {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut code = self.hex4()?;
                            // A surrogate pair is one character. A lone surrogate is not.
                            if (0xD800..0xDC00).contains(&code)
                                && self.bytes.get(self.index..self.index + 2) == Some(b"\\u")
                            {
                                self.index += 2;
                                let low = self.hex4()?;
                                if (0xDC00..0xE000).contains(&low) {
                                    code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                }
                            }
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        }
                        _ => return Err("a bad escape".into()),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_integer_length_survives() {
        let value = parse(r#"{"length":254866}"#).unwrap();
        assert_eq!(value.get("length").and_then(Json::as_i32), Some(254866));
    }

    #[test]
    fn a_fraction_is_not_an_integer_length() {
        let value = parse("254866.5").unwrap();
        assert_eq!(value.as_i32(), None);
    }

    #[test]
    fn a_body_over_the_bound_is_refused() {
        let big = " ".repeat(MAX_BYTES + 1);
        assert!(parse(&big).is_err());
    }
}
