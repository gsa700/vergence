use super::*;
use crate::parse::{Look, Node, is_word};

fn re(p: &str) -> Regex {
    Regex::new(p, Options::default()).unwrap_or_else(|e| panic!("{p}: {e}"))
}

fn icase(p: &str) -> Regex {
    Regex::new(p, Options { ignore_case: true }).unwrap()
}

/// Every match's text.
fn all<'t>(r: &Regex, text: &'t str) -> Vec<&'t str> {
    r.find_iter(text).map(|(a, b)| &text[a..b]).collect()
}

#[test]
fn characters_classes_and_case() {
    assert_eq!(all(&re("a.c"), "abc a-c a\nc"), ["abc", "a-c"], ". is not a line break");
    assert_eq!(all(&re("[a-c]+"), "xabcax"), ["abca"]);
    assert_eq!(all(&re("[^a-c ]+"), "ab xy c"), ["xy"]);
    assert_eq!(all(&re(r"\d+"), "a12 b3 ٣"), ["12", "3"], "\\d is ASCII digits");
    assert_eq!(all(&re(r"\w+"), "héllo wörld_1 !"), ["héllo", "wörld_1"]);
    assert_eq!(all(&re(r"\S+"), " a  bc "), ["a", "bc"]);
    assert_eq!(all(&re(r"[\d.]+"), "v1.25 ok"), ["1.25"]);
    assert_eq!(all(&re(r"[-a]+"), "a-b"), ["a-"], "a dash at the edge is a dash");
    assert_eq!(all(&re(r"\u{e9}|\x41"), "café A"), ["é", "A"]);
    assert_eq!(all(&re(r"a\.b\*"), "a.b* axb"), ["a.b*"]);
    assert_eq!(all(&re("x{y"), "x{y"), ["x{y"], "a brace that counts nothing is itself");
    assert_eq!(all(&icase("straße"), "STRASSE Straße STRAßE"), ["Straße", "STRAßE"]);
    assert_eq!(all(&icase("[a-c]x"), "Bx bX dx"), ["Bx", "bX"]);
    assert_eq!(all(&icase("[^a]"), "aAb"), ["b"], "negation after case");
}

#[test]
fn edges_alternation_and_repetition() {
    assert_eq!(all(&re("^a"), "aa\na"), ["a", "a"], "^ at each line's start");
    assert_eq!(all(&re("a$"), "aa\nba"), ["a", "a"]);
    assert_eq!(all(&re(r"\bcat\b"), "cat concat cat."), ["cat", "cat"]);
    assert_eq!(all(&re(r"\Bat"), "at cat"), ["at"]);
    assert_eq!(re("a|ab").find_at("ab", 0), Some((0, 1)), "the first branch is preferred");
    assert_eq!(re("ab|a").find_at("ab", 0), Some((0, 2)));
    assert_eq!(re("a+").find_at("baaa", 0), Some((1, 4)), "the leftmost, then the longest greedy");
    assert_eq!(re("a+?").find_at("aaa", 0), Some((0, 1)), "lazy");
    assert_eq!(re("<.*>").find_at("<a><b>", 0), Some((0, 6)));
    assert_eq!(re("<.*?>").find_at("<a><b>", 0), Some((0, 3)));
    assert_eq!(all(&re("a{2}"), "aaaaa"), ["aa", "aa"]);
    assert_eq!(all(&re("a{2,}"), "a aa aaaa"), ["aa", "aaaa"]);
    assert_eq!(all(&re("a{1,2}"), "aaa"), ["aa", "a"]);
    assert_eq!(all(&re("a{1,2}?"), "aaa"), ["a", "a", "a"]);
    assert_eq!(all(&re("x?"), "ab"), ["", "", ""], "empty matches: before, between, after");
    assert_eq!(all(&re("a*"), "baa"), ["", "aa"], "none empty where the last ended");
    assert!(re("").is_match(""));
}

#[test]
fn groups_and_replacements() {
    let r = re(r"(\w+)@(\w+)\.com");
    let c = r.captures_at("mail dave@example.com now", 0).unwrap();
    assert_eq!(c.whole(), (5, 21));
    assert_eq!(c.get(1), Some((5, 9)));
    assert_eq!(c.get(2), Some((10, 17)));
    assert_eq!(r.groups(), 3);
    let text = "dave@example.com";
    let c = r.captures_at(text, 0).unwrap();
    assert_eq!(r.expand(&c, text, "$2: $1 ($0) $$5 ${1}x $9"), "example: dave (dave@example.com) $5 davex ");
    let r = re(r"(?<year>\d{4})-(?P<month>\d\d)");
    let text = "2026-12";
    let c = r.captures_at(text, 0).unwrap();
    assert_eq!(r.group_named("month"), Some(2));
    assert_eq!(r.expand(&c, text, "$month/${year}\\n\\t\\\\"), "12/2026\n\t\\");
    let r = re("(a)|(b)");
    let c = r.captures_at("b", 0).unwrap();
    assert_eq!((c.get(1), c.get(2)), (None, Some((0, 1))), "a group that took no part");
    assert_eq!(r.expand(&c, "b", "[$1]"), "[]");
    let r = re("(?:a(b)?)+");
    assert_eq!(r.captures_at("aba", 0).unwrap().get(1), Some((1, 2)), "the last time the group took part");
    assert!(re(r"a\nb").mentions_line_break());
    assert!(!re(r"a\\nb").mentions_line_break());
}

#[test]
fn mistakes_are_said() {
    for (p, says) in [
        ("(ab", "not closed: add )"),
        ("ab)", "has no ("),
        ("[ab", "not closed: add ]"),
        ("[]", "Empty brackets"),
        ("*a", "Nothing before *"),
        ("a**", "repeated"),
        ("a{3,2}", "less than n"),
        ("a{1001}", "at most 1000"),
        ("[z-a]", "backwards"),
        (r"(a)\1", "Back-references"),
        ("(?=a)", "Lookahead"),
        ("(?<=a)", "Lookahead and lookbehind"),
        (r"\q", "is not an escape"),
        (r"a\", "escapes nothing"),
        (r"[\b]", "means nothing inside"),
        (r"[a-\d]", "ends with a character"),
        ("(?<1x>a)", "name"),
        ("(?<n>a)(?<n>b)", "Two groups"),
        (r"\u{110000}", "hexadecimal"),
        ("(?:a{1000}){1000}", "too large"),
    ] {
        match Regex::new(p, Options::default()) {
            Ok(_) => panic!("{p} was taken"),
            Err(e) => assert!(e.message.contains(says), "{p}: {}", e.message),
        }
    }
    let deep = "(".repeat(DEPTH_MOST + 1) + &")".repeat(DEPTH_MOST + 1);
    assert!(Regex::new(&deep, Options::default()).unwrap_err().message.contains("nest"));
    let ok = "(".repeat(DEPTH_MOST) + "a" + &")".repeat(DEPTH_MOST);
    assert!(re(&ok).is_match("a"));
    assert!(Regex::new(&"a".repeat(PATTERN_MOST + 1), Options::default()).is_err());
}

/// The patterns that take backtracking engines forever end at once here.
#[test]
fn never_slow() {
    let long = "a".repeat(20_000);
    let start = std::time::Instant::now();
    for p in ["(a*)*b", "(a|aa)*c", "(a+a+)+b", "(?:a?){30}a{30}b", "(.*a){12}z", "(\\w+\\s?)*$z"] {
        assert_eq!(re(p).find_at(&long, 0), None, "{p}");
    }
    let took = start.elapsed();
    assert!(took.as_secs() < 30, "{took:?}");
    // Starts skipped to a possible first character: a rare letter in a long line.
    let mut text = "x".repeat(1_000_000);
    text.push('q');
    let start = std::time::Instant::now();
    assert_eq!(re("q[a-z]*").find_at(&text, 0), Some((1_000_000, 1_000_001)));
    assert!(start.elapsed().as_secs() < 5);
}

// --- A slow reference: backtracking over the tree, for small cases ---

struct Reference<'t> {
    text: &'t str,
    ignore_case: bool,
    budget: u64,
}

type K<'k> = &'k mut dyn FnMut(&mut Reference, usize, &mut Vec<Option<usize>>) -> bool;

impl Reference<'_> {
    fn one(&self, n: &Node, c: char) -> bool {
        let fold = |c: char| c.to_lowercase().collect::<String>();
        match n {
            Node::Char(x) => c == *x || (self.ignore_case && single(c, true) == single(*x, true)),
            Node::Any => c != '\n',
            Node::Class(k) => {
                let _ = fold;
                let has =
                    k.has_raw(c) || (self.ignore_case && (k.has_raw(single(c, true)) || k.has_raw(single(c, false))));
                has != k.negated
            }
            _ => false,
        }
    }

    fn holds(&self, l: Look, pos: usize) -> bool {
        let before = self.text[..pos].chars().next_back();
        let after = self.text[pos..].chars().next();
        match l {
            Look::LineStart => before.is_none_or(|c| c == '\n'),
            Look::LineEnd => after.is_none_or(|c| c == '\n'),
            Look::WordEdge => before.is_some_and(is_word) != after.is_some_and(is_word),
            Look::NotWordEdge => before.is_some_and(is_word) == after.is_some_and(is_word),
        }
    }

    fn bt(&mut self, n: &Node, pos: usize, caps: &mut Vec<Option<usize>>, k: K) -> bool {
        if self.budget == 0 {
            return false;
        }
        self.budget -= 1;
        match n {
            Node::Empty => k(self, pos, caps),
            Node::Char(_) | Node::Any | Node::Class(_) => match self.text[pos..].chars().next() {
                Some(c) if self.one(n, c) => k(self, pos + c.len_utf8(), caps),
                _ => false,
            },
            Node::Look(l) => self.holds(*l, pos) && k(self, pos, caps),
            Node::Group(inner, None) => self.bt(inner, pos, caps, k),
            Node::Group(inner, Some(i)) => {
                let (s, e) = (2 * i, 2 * i + 1);
                let old = (caps[s], caps[e]);
                caps[s] = Some(pos);
                let ok = self.bt(inner, pos, caps, &mut |r, end, caps| {
                    let was = caps[e];
                    caps[e] = Some(end);
                    if k(r, end, caps) {
                        return true;
                    }
                    caps[e] = was;
                    false
                });
                if !ok {
                    (caps[s], caps[e]) = old;
                }
                ok
            }
            Node::Concat(items) => self.seq(items, pos, caps, k),
            Node::Alt(bs) => bs.iter().any(|b| self.bt(b, pos, caps, k)),
            Node::Repeat { node, min, max, greedy } => self.rep(node, *min, *max, *greedy, 0, pos, caps, k),
        }
    }

    fn seq(&mut self, items: &[Node], pos: usize, caps: &mut Vec<Option<usize>>, k: K) -> bool {
        match items.split_first() {
            None => k(self, pos, caps),
            Some((first, rest)) => self.bt(first, pos, caps, &mut |r, p, caps| r.seq(rest, p, caps, k)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rep(
        &mut self,
        n: &Node,
        min: u32,
        max: Option<u32>,
        greedy: bool,
        count: u32,
        pos: usize,
        caps: &mut Vec<Option<usize>>,
        k: K,
    ) -> bool {
        let more = max.is_none_or(|m| count < m);
        let again = |r: &mut Reference, caps: &mut Vec<Option<usize>>, k: K| {
            more && r.bt(n, pos, caps, &mut |r, p, caps| {
                // An empty turn past the least does not count (the
                // machine's loop meets itself where it began).
                if p == pos && count >= min && max.is_none() {
                    return false;
                }
                r.rep(n, min, max, greedy, count + 1, p, caps, k)
            })
        };
        if count < min {
            return again(self, caps, k);
        }
        // Greedy tries one more turn first; lazy, the rest of the pattern.
        if greedy {
            return again(self, caps, k) || k(self, pos, caps);
        }
        k(self, pos, caps) || again(self, caps, k)
    }

    /// The first match at or after each place, as the machine finds it; None
    /// when it ran out of budget.
    fn find(&mut self, n: &Node, groups: usize) -> Option<Option<(usize, usize)>> {
        let mut starts: Vec<usize> = self.text.char_indices().map(|(i, _)| i).collect();
        starts.push(self.text.len());
        for s in starts {
            let mut caps = vec![None; 2 * groups];
            let mut found = None;
            self.bt(n, s, &mut caps, &mut |_, e, _| {
                found = Some(e);
                true
            });
            if self.budget == 0 {
                return None;
            }
            if let Some(e) = found {
                return Some(Some((s, e)));
            }
        }
        Some(None)
    }
}

fn single(c: char, lower: bool) -> char {
    let mut it: Box<dyn Iterator<Item = char>> =
        if lower { Box::new(c.to_lowercase()) } else { Box::new(c.to_uppercase()) };
    match (it.next(), it.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

const PIECES: &[&str] = &[
    "a", "b", "c", "ab", ".", "[ab]", "[^a]", "[a-c]", r"\d", r"\w", r"\s", r"\W", r"\b", r"\B", "^", "$", "(", ")",
    "(?:", "(?<n>", "|", "*", "+", "?", "*?", "+?", "??", "{2}", "{0,2}", "{1,}", "{", "}", "]", "[", "\\", " ", "1",
    "é", "A", "-", r"\n", r"\x{e9}",
];

const LETTERS: &[char] = &['a', 'b', 'c', 'A', ' ', '1', '\n', 'é', '_', '-'];

/// Random patterns: none may panic the parser, the compiler or a search; each
/// that is taken finds what the slow reference finds. FUZZ_ITERS lengthens it
/// (tools/fuzz-long.sh finds this crate by that name).
#[test]
fn fuzz_against_the_reference() {
    let mut rng = vergence_fuzz::Rng::new(0x7265_6765);
    let n = vergence_fuzz::iters(4000);
    let (mut taken, mut compared) = (0, 0);
    for _ in 0..n {
        let mut p = String::new();
        for _ in 0..1 + rng.below(8) {
            p.push_str(PIECES[rng.below(PIECES.len())]);
        }
        vergence_fuzz::trying("vergence-regex fuzz", p.as_bytes());
        let ignore_case = rng.one_in(4);
        let Ok(r) = Regex::new(&p, Options { ignore_case }) else { continue };
        taken += 1;
        let parsed = parse::parse(&p).unwrap();
        for _ in 0..4 {
            let text: String = (0..rng.below(9)).map(|_| LETTERS[rng.below(LETTERS.len())]).collect();
            let got = r.find_at(&text, 0);
            let _ = r.find_iter(&text).count();
            let mut reference = Reference { text: &text, ignore_case, budget: 200_000 };
            if let Some(want) = reference.find(&parsed.node, parsed.groups) {
                compared += 1;
                assert_eq!(got, want, "pattern {p:?} in {text:?} (ignore case {ignore_case})");
            }
        }
    }
    assert!(taken > n / 10 && compared > n / 10, "{taken} taken, {compared} compared");
}

/// Random bytes as a pattern and as text: nothing panics.
#[test]
fn fuzz_bytes() {
    let mut rng = vergence_fuzz::Rng::new(41);
    for _ in 0..vergence_fuzz::iters(3000) {
        let (pn, tn) = (rng.below(24), rng.below(64));
        let p = String::from_utf8_lossy(&rng.bytes(pn)).into_owned();
        let t = String::from_utf8_lossy(&rng.bytes(tn)).into_owned();
        if let Ok(r) = Regex::new(&p, Options { ignore_case: rng.one_in(2) }) {
            for c in r.captures_iter(&t) {
                let _ = r.expand(&c, &t, &p);
            }
        }
    }
}
