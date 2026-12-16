//! The Pike machine: every thread through the program moves one character
//! at a time, together, so a search costs the text's length times the
//! program's at most. Threads are kept in priority order (the order a
//! backtracking engine would try them), and once one matches, those after it
//! stop: the match is the one a backtracking engine would find first.

use crate::parse::{Look, is_word};
use crate::prog::{Inst, Program};

type Slots = Box<[Option<usize>]>;

struct List {
    threads: Vec<(usize, Slots)>,
}

enum Frame {
    Explore(usize),
    Restore(usize, Option<usize>),
}

struct Machine<'p, 't> {
    prog: &'p Program,
    text: &'t str,
    /// The generation each instruction was last added in (no thread twice).
    seen: Vec<u64>,
    stack: Vec<Frame>,
}

/// Lowercase and uppercase of `c`, when each is one character.
fn lower(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

fn upper(c: char) -> char {
    let mut u = c.to_uppercase();
    match (u.next(), u.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

impl Machine<'_, '_> {
    fn accepts(&self, pc: usize, c: char) -> bool {
        let p = self.prog;
        match p.insts[pc] {
            Inst::Char(x) => c == x || (p.ignore_case && lower(c) == lower(x)),
            Inst::Any => c != '\n',
            Inst::Class(k) => {
                let k = &p.classes[k];
                let has = k.has_raw(c) || (p.ignore_case && (k.has_raw(lower(c)) || k.has_raw(upper(c))));
                has != k.negated
            }
            _ => false,
        }
    }

    fn holds(&self, look: Look, pos: usize) -> bool {
        let before = self.text[..pos].chars().next_back();
        let after = self.text[pos..].chars().next();
        match look {
            Look::LineStart => before.is_none_or(|c| c == '\n'),
            Look::LineEnd => after.is_none_or(|c| c == '\n'),
            Look::WordEdge | Look::NotWordEdge => {
                let edge = before.is_some_and(is_word) != after.is_some_and(is_word);
                edge == (look == Look::WordEdge)
            }
        }
    }

    /// Adds the thread at `pc` to `list`, following jumps, splits, saves and
    /// assertions to the instructions that consume or match.
    fn add(&mut self, list: &mut List, gen_: u64, pc: usize, slots: &mut [Option<usize>], pos: usize) {
        self.stack.push(Frame::Explore(pc));
        while let Some(f) = self.stack.pop() {
            match f {
                Frame::Restore(s, v) => slots[s] = v,
                Frame::Explore(pc) => {
                    if self.seen[pc] == gen_ {
                        continue;
                    }
                    self.seen[pc] = gen_;
                    match self.prog.insts[pc] {
                        Inst::Jmp(x) => self.stack.push(Frame::Explore(x)),
                        Inst::Split(x, y) => {
                            self.stack.push(Frame::Explore(y));
                            self.stack.push(Frame::Explore(x));
                        }
                        Inst::Save(s) => {
                            self.stack.push(Frame::Restore(s, slots[s]));
                            slots[s] = Some(pos);
                            self.stack.push(Frame::Explore(pc + 1));
                        }
                        Inst::Look(l) => {
                            if self.holds(l, pos) {
                                self.stack.push(Frame::Explore(pc + 1));
                            }
                        }
                        _ => list.threads.push((pc, Box::from(&*slots))),
                    }
                }
            }
        }
    }
}

/// The first match at or after `start`: its slots.
pub(crate) fn search(prog: &Program, text: &str, start: usize) -> Option<Vec<Option<usize>>> {
    let mut m = Machine { prog, text, seen: vec![0; prog.insts.len()], stack: Vec::new() };
    let mut clist = List { threads: Vec::new() };
    let mut nlist = List { threads: Vec::new() };
    let mut gen_ = 1u64;
    let mut matched: Option<Slots> = None;
    let mut fresh: Vec<Option<usize>> = vec![None; prog.slots];
    let mut pos = start;
    loop {
        if matched.is_none() {
            if clist.threads.is_empty()
                && let Some(first) = &prog.first
            {
                // Nothing running: on to where a match can begin.
                match text[pos..].char_indices().find(|(_, c)| first.iter().any(|pc| m.accepts(*pc, *c))) {
                    Some((k, _)) => pos += k,
                    None => return None,
                }
            }
            if clist.threads.is_empty() {
                // A new place: what was seen at the last one no longer counts.
                gen_ += 1;
            }
            fresh.fill(None);
            m.add(&mut clist, gen_, 0, &mut fresh, pos);
        }
        let c = text[pos..].chars().next();
        if clist.threads.is_empty() {
            // Nothing running: a match found is done; else on to the next place.
            match (matched.is_some(), c) {
                (false, Some(ch)) => {
                    pos += ch.len_utf8();
                    continue;
                }
                _ => break,
            }
        }
        let next = pos + c.map_or(0, char::len_utf8);
        gen_ += 1;
        for (pc, slots) in clist.threads.drain(..) {
            match prog.insts[pc] {
                Inst::Match => {
                    matched = Some(slots);
                    // The threads after this one have lower priority.
                    break;
                }
                _ => {
                    if let Some(ch) = c
                        && m.accepts(pc, ch)
                    {
                        let mut s = slots;
                        m.add(&mut nlist, gen_, pc + 1, &mut s, next);
                    }
                }
            }
        }
        clist.threads.clear();
        std::mem::swap(&mut clist, &mut nlist);
        if c.is_none() {
            break;
        }
        pos = next;
    }
    matched.map(|s| s.into_vec())
}
