//! The Compose key's sequences, for the Keyboard page's sheet (Settings >
//! Keyboard > Show Sequences…): read from the same compose file our apps
//! type them from (vergence-ui's keyboard.rs, through xkbcommon), so what is
//! listed is what works here. The file: $XCOMPOSEFILE, else ~/.XCompose,
//! else the locale's, as compose.dir names it; `include` lines followed.
//! Only sequences that begin with the Compose key (Multi_key) and whose keys
//! can be named are listed; dead keys need no Compose key.

use std::path::{Path, PathBuf};

/// One sequence: the keys after the Compose key, as they are named on a
/// keyboard ("e", "'"), what it types, and the file's name for that.
#[derive(Debug, Clone, PartialEq)]
pub struct Sequence {
    pub keys: Vec<String>,
    pub text: String,
    pub name: String,
}

/// The sheet's groups, in the order shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Letters,
    Punctuation,
    Currency,
    Math,
    Arrows,
    Fractions,
    Symbols,
}

impl Group {
    pub const ALL: [Group; 7] = [
        Group::Letters,
        Group::Punctuation,
        Group::Currency,
        Group::Math,
        Group::Arrows,
        Group::Fractions,
        Group::Symbols,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Group::Letters => "Accented letters",
            Group::Punctuation => "Quotes, dashes and punctuation",
            Group::Currency => "Currency",
            Group::Math => "Math",
            Group::Arrows => "Arrows",
            Group::Fractions => "Fractions",
            Group::Symbols => "Symbols",
        }
    }
}

/// Which group a typed text goes in, by its first character.
pub fn group_of(text: &str) -> Group {
    let Some(c) = text.chars().next() else { return Group::Symbols };
    let u = c as u32;
    match c {
        '¼' | '½' | '¾' => Group::Fractions,
        _ if (0x2150..=0x215F).contains(&u) || (0x2189..=0x2189).contains(&u) => Group::Fractions,
        '$' | '¢' | '£' | '¤' | '¥' => Group::Currency,
        _ if (0x20A0..=0x20CF).contains(&u) => Group::Currency,
        _ if (0x2190..=0x21FF).contains(&u) || (0x27F0..=0x27FF).contains(&u) => Group::Arrows,
        '±' | '×' | '÷' | '¬' | '°' | 'µ' | '¹' | '²' | '³' | '∞' => Group::Math,
        _ if (0x2200..=0x22FF).contains(&u) || (0x2070..=0x209F).contains(&u) || (0x2A00..=0x2AFF).contains(&u) => {
            Group::Math
        }
        '«' | '»' | '¡' | '¿' | '·' | '\'' | '"' | '-' => Group::Punctuation,
        _ if (0x2010..=0x205F).contains(&u) || (0x3008..=0x3011).contains(&u) => Group::Punctuation,
        _ if c.is_alphabetic() => Group::Letters,
        _ => Group::Symbols,
    }
}

/// Shown before anything is searched for: the letters of Western European
/// and Central European languages, and every other group whole. The rest
/// (Vietnamese and Greek letters, and the like) is found by searching.
pub fn common(s: &Sequence) -> bool {
    match group_of(&s.text) {
        Group::Letters => s.text.chars().all(|c| (0xC0..=0x17F).contains(&(c as u32))),
        Group::Symbols => s.text.chars().all(|c| (c as u32) < 0x2800),
        _ => true,
    }
}

/// Whether a sequence answers a search: its character, its keys as typed
/// ("o c", "oc"), or its name: every word of two letters or more the start of
/// one of the name's words, in any order and case ("euro", "small acute").
/// A lone letter is a key, not a name's start (every name has an e).
pub fn matches(s: &Sequence, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    if s.text == q || s.keys.join(" ") == q || s.keys.concat() == q {
        return true;
    }
    let name = s.name.to_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let asked: Vec<String> =
        q.to_lowercase().split_whitespace().filter(|w| w.chars().count() >= 2).map(String::from).collect();
    !asked.is_empty() && asked.iter().all(|a| words.iter().any(|w| w.starts_with(a.as_str())))
}

/// A key's name in the compose file as a keyboard names it ("apostrophe"
/// is '), or None for one we would not know how to say.
pub fn key_label(name: &str) -> Option<String> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c.is_ascii_alphanumeric()
    {
        return Some(c.to_string());
    }
    let named = match name {
        "space" => "Space",
        "apostrophe" => "'",
        "grave" => "`",
        "quotedbl" => "\"",
        "minus" => "-",
        "plus" => "+",
        "equal" => "=",
        "less" => "<",
        "greater" => ">",
        "slash" => "/",
        "backslash" => "\\",
        "comma" => ",",
        "period" => ".",
        "colon" => ":",
        "semicolon" => ";",
        "exclam" => "!",
        "question" => "?",
        "asciitilde" => "~",
        "asciicircum" => "^",
        "underscore" => "_",
        "numbersign" => "#",
        "parenleft" => "(",
        "parenright" => ")",
        "bracketleft" => "[",
        "bracketright" => "]",
        "braceleft" => "{",
        "braceright" => "}",
        "bar" => "|",
        "at" => "@",
        "percent" => "%",
        "ampersand" => "&",
        "asterisk" => "*",
        "dollar" => "$",
        _ => {
            // U00E9: a character by its number.
            let hex = name.strip_prefix('U').filter(|h| h.len() >= 4)?;
            let c = char::from_u32(u32::from_str_radix(hex, 16).ok()?)?;
            return (!c.is_control()).then(|| c.to_string());
        }
    };
    Some(named.to_string())
}

/// The quoted text of a sequence's right side, its escapes read: \n, an
/// octal byte (\251) or a hex one (\xa9), as xkbcommon reads them; the
/// bytes are UTF-8, as xkbcommon takes them.
fn quoted(s: &str) -> Option<String> {
    let start = s.find('"')? + 1;
    let mut out: Vec<u8> = Vec::new();
    let mut chars = s[start..].chars().peekable();
    let mut buf = [0u8; 4];
    while let Some(c) = chars.next() {
        match c {
            // Not UTF-8 (an old Latin-1 file's \251): xkbcommon skips the line, so do we.
            '"' => return String::from_utf8(out).ok(),
            '\\' => match chars.next()? {
                'n' => out.push(b'\n'),
                d @ '0'..='7' => {
                    let mut v = d.to_digit(8)?;
                    for _ in 0..2 {
                        match chars.peek().and_then(|c| c.to_digit(8)) {
                            Some(n) => {
                                v = v * 8 + n;
                                chars.next();
                            }
                            None => break,
                        }
                    }
                    out.push(u8::try_from(v).ok()?);
                }
                'x' if chars.peek().is_some_and(|c| c.is_ascii_hexdigit()) => {
                    let mut v = 0u32;
                    for _ in 0..2 {
                        match chars.peek().and_then(|c| c.to_digit(16)) {
                            Some(n) => {
                                v = v * 16 + n;
                                chars.next();
                            }
                            None => break,
                        }
                    }
                    out.push(v as u8);
                }
                c => out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes()),
            },
            c => out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes()),
        }
    }
    None
}

/// The sequences in a compose file's text; `include` lines are read with
/// `include` (its argument as the line gives it, %L and %S and %H already
/// put in), at most four deep.
pub fn parse(text: &str, include: &dyn Fn(&str) -> Option<String>) -> Vec<Sequence> {
    fn walk(text: &str, include: &dyn Fn(&str) -> Option<String>, depth: u32, out: &mut Vec<Sequence>) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("include") {
                if depth < 4
                    && let Some(path) = quoted(rest)
                    && let Some(t) = include(&path)
                {
                    walk(&t, include, depth + 1, out);
                }
                continue;
            }
            let Some((left, right)) = line.split_once(':') else { continue };
            let names: Vec<&str> =
                left.split('<').skip(1).filter_map(|t| t.split_once('>').map(|(n, _)| n.trim())).collect();
            if names.len() < 2 || names[0] != "Multi_key" {
                continue;
            }
            let Some(keys) = names[1..].iter().map(|n| key_label(n)).collect::<Option<Vec<_>>>() else { continue };
            let Some(text) = quoted(right).filter(|t| !t.is_empty() && !t.chars().any(char::is_control)) else {
                continue;
            };
            let name = right.split_once('#').map(|(_, n)| n.trim().to_string()).unwrap_or_default();
            out.push(Sequence { keys, text, name });
        }
    }
    let mut all = Vec::new();
    walk(text, include, 0, &mut all);
    // One a character: the shortest way to it (the file often has several).
    let mut best: Vec<Sequence> = Vec::new();
    for s in all {
        match best.iter_mut().find(|b| b.text == s.text) {
            Some(b) if s.keys.len() < b.keys.len() => *b = s,
            Some(_) => {}
            None => best.push(s),
        }
    }
    best
}

/// The system's compose folder.
const LOCALE_DIR: &str = "/usr/share/X11/locale";

/// The locale's compose file, from compose.dir (its lines: "file  locale",
/// or "file: locale").
fn locale_file(dir: &Path, locale: &str) -> Option<PathBuf> {
    let table = std::fs::read_to_string(dir.join("compose.dir")).ok()?;
    table.lines().find_map(|l| {
        let l = l.trim();
        if l.starts_with('#') {
            return None;
        }
        let (file, name) = l.split_once(|c: char| c == ':' || c.is_whitespace())?;
        (name.trim() == locale).then(|| dir.join(file.trim()))
    })
}

/// The locale as xkbcommon looks it up: LC_ALL, else LC_CTYPE, else LANG,
/// else C. xkbcommon reads C as en_US.UTF-8: compose.dir points C at the
/// Latin-1 iso8859-1 file, which it cannot read, and a C locale is nearly
/// always UTF-8 left unset. The sheet lists what that table types.
fn locale() -> String {
    let named = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "C".into());
    if named == "C" { "en_US.UTF-8".into() } else { named }
}

/// Every sequence our apps can type here, or none where there is no
/// compose file (the sheet says so).
pub fn load() -> Vec<Sequence> {
    let dir = Path::new(LOCALE_DIR);
    let loc = locale();
    let system = locale_file(dir, &loc).or_else(|| locale_file(dir, "en_US.UTF-8"));
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let first = std::env::var_os("XCOMPOSEFILE")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".XCompose")).filter(|p| p.is_file()))
        .or_else(|| system.clone());
    let Some(text) = first.and_then(|p| std::fs::read_to_string(p).ok()) else { return Vec::new() };
    let include = |path: &str| -> Option<String> {
        let p = if path == "%L" {
            system.clone()?
        } else {
            let mut p = path.replace("%S", LOCALE_DIR);
            if let Some(h) = home.as_ref() {
                p = p.replace("%H", &h.to_string_lossy());
            }
            PathBuf::from(p)
        };
        std::fs::read_to_string(p).ok()
    };
    parse(&text, &include)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r##"# A compose file's lines.
<Multi_key> <e> <apostrophe>	: "é"	eacute # LATIN SMALL LETTER E WITH ACUTE
<Multi_key> <apostrophe> <e>	: "é"	eacute # LATIN SMALL LETTER E WITH ACUTE
<Multi_key> <o> <c>		: "©"	copyright # COPYRIGHT SIGN
<Multi_key> <minus> <minus> <minus> : "—" emdash # EM DASH
<Multi_key> <1> <2>		: "½"	onehalf # VULGAR FRACTION ONE HALF
<Multi_key> <minus> <greater>	: "→"	U2192 # RIGHTWARDS ARROW
<Multi_key> <equal> <e>	: "€"	EuroSign # EURO SIGN
<Multi_key> <quotedbl> <backslash> : "\"\\" # two escapes
<dead_acute> <e>		: "é"	eacute # dead keys are not listed
<Multi_key> <KP_Add> <KP_Add>	: "#"	numbersign # keys we cannot name
include "%L"
"##;

    #[test]
    fn a_compose_file_read() {
        let got =
            parse(FILE, &|p| (p == "%L").then(|| "<Multi_key> <x> <x> : \"×\" multiply # MULTIPLICATION SIGN".into()));
        let texts: Vec<&str> = got.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(
            texts,
            ["é", "©", "—", "½", "→", "€", "\"\\", "×"],
            "one a character; dead keys and unnamed keys left out"
        );
        assert_eq!(got[0].keys, ["e", "'"]);
        assert_eq!(got[0].name, "LATIN SMALL LETTER E WITH ACUTE");
        assert_eq!(got[2].keys, ["-", "-", "-"]);
        assert_eq!(got[7].keys, ["x", "x"], "from the included file");
    }

    #[test]
    fn groups_and_search() {
        let got = parse(FILE, &|_| None);
        let group = |t: &str| group_of(t);
        assert_eq!(
            (group("é"), group("—"), group("€"), group("½"), group("→"), group("×"), group("©")),
            (
                Group::Letters,
                Group::Punctuation,
                Group::Currency,
                Group::Fractions,
                Group::Arrows,
                Group::Math,
                Group::Symbols
            )
        );
        let find = |q: &str| got.iter().filter(|s| matches(s, q)).map(|s| s.text.clone()).collect::<Vec<_>>();
        assert_eq!(find("euro"), ["€"]);
        assert_eq!(find("small acute"), ["é"]);
        assert_eq!(find("©"), ["©"]);
        assert_eq!(find("o c"), ["©"]);
        assert_eq!(find("").len(), got.len());
        // Common: Western and Central European letters, not every script's.
        let vi = Sequence { keys: vec!["a".into()], text: "ầ".into(), name: String::new() };
        assert!(common(&got[0]) && !common(&vi));
    }

    #[test]
    fn keys_named_as_on_a_keyboard() {
        assert_eq!(key_label("a").as_deref(), Some("a"));
        assert_eq!(key_label("apostrophe").as_deref(), Some("'"));
        assert_eq!(key_label("U00E9").as_deref(), Some("é"));
        assert_eq!(key_label("KP_Add"), None);
        assert_eq!(key_label("dead_acute"), None);
    }

    #[test]
    fn escapes_read_as_xkbcommon_reads_them() {
        assert_eq!(quoted(r#" "\302\251" copyright"#).as_deref(), Some("©"));
        assert_eq!(quoted(r#" "\xc2\xa9""#).as_deref(), Some("©"));
        assert_eq!(quoted(r#" "\"\\" "#).as_deref(), Some("\"\\"));
        // A Latin-1 file's byte is not UTF-8: the line is left out.
        assert_eq!(quoted(r#" "\251"	copyright"#), None);
        let got = parse("<Multi_key> <o> <c> : \"\\251\" copyright\n<Multi_key> <c> <c> : \"\\302\\251\"", &|_| None);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].keys, ["c", "c"]);
    }

    #[test]
    fn this_machines_file_if_it_has_one() {
        let all = load();
        if all.is_empty() {
            return;
        }
        assert!(all.iter().any(|s| s.text == "©"), "Compose o c is in every locale's file");
        assert!(all.iter().all(|s| !s.keys.is_empty()));
    }
}
