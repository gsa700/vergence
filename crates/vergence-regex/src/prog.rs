//! The tree compiled to a program for the Pike machine (vm.rs): a list of
//! instructions, each consuming one character or steering (split, jump,
//! save a place, check a line's edge or a word's).

use crate::PROGRAM_MOST;
use crate::parse::{Class, Error, Look, Node};

#[derive(Clone, Debug)]
pub(crate) enum Inst {
    Char(char),
    /// Any character but a line break.
    Any,
    Class(usize),
    Look(Look),
    /// Both ways, the first preferred.
    Split(usize, usize),
    Jmp(usize),
    /// The place reached, into this slot (group `n`: slots 2n and 2n+1).
    Save(usize),
    Match,
}

#[derive(Clone, Debug)]
pub(crate) struct Program {
    pub(crate) insts: Vec<Inst>,
    pub(crate) classes: Vec<Class>,
    pub(crate) slots: usize,
    pub(crate) ignore_case: bool,
    /// What the first character of any match can be, when every match has
    /// one (none when a match may be empty or begin with anything): a
    /// search skips ahead to such a character instead of trying each place.
    pub(crate) first: Option<Vec<usize>>,
}

pub(crate) fn compile(node: &Node, groups: usize, ignore_case: bool) -> Result<Program, Error> {
    let mut c = Compiler { insts: Vec::new(), classes: Vec::new() };
    c.push(Inst::Save(0))?;
    c.node(node)?;
    c.push(Inst::Save(1))?;
    c.push(Inst::Match)?;
    let mut p = Program { insts: c.insts, classes: c.classes, slots: 2 * groups, ignore_case, first: None };
    p.first = first_set(&p);
    Ok(p)
}

struct Compiler {
    insts: Vec<Inst>,
    classes: Vec<Class>,
}

impl Compiler {
    fn push(&mut self, i: Inst) -> Result<usize, Error> {
        if self.insts.len() >= PROGRAM_MOST {
            return Err(Error { message: "The pattern is too large: fewer or smaller repetitions".into(), at: 0 });
        }
        self.insts.push(i);
        Ok(self.insts.len() - 1)
    }

    fn here(&self) -> usize {
        self.insts.len()
    }

    fn node(&mut self, n: &Node) -> Result<(), Error> {
        match n {
            Node::Empty => {}
            Node::Char(c) => {
                self.push(Inst::Char(*c))?;
            }
            Node::Any => {
                self.push(Inst::Any)?;
            }
            Node::Class(k) => {
                self.classes.push(k.clone());
                self.push(Inst::Class(self.classes.len() - 1))?;
            }
            Node::Look(l) => {
                self.push(Inst::Look(*l))?;
            }
            Node::Group(inner, index) => match index {
                Some(i) => {
                    self.push(Inst::Save(2 * i))?;
                    self.node(inner)?;
                    self.push(Inst::Save(2 * i + 1))?;
                }
                None => self.node(inner)?,
            },
            Node::Concat(items) => {
                for i in items {
                    self.node(i)?;
                }
            }
            Node::Alt(branches) => {
                // split L1, next; L1: a; jmp end; next: split L2, ...; last: z; end:
                let mut jumps = Vec::new();
                for (k, b) in branches.iter().enumerate() {
                    if k + 1 < branches.len() {
                        let split = self.push(Inst::Split(0, 0))?;
                        self.node(b)?;
                        jumps.push(self.push(Inst::Jmp(0))?);
                        let next = self.here();
                        self.insts[split] = Inst::Split(split + 1, next);
                    } else {
                        self.node(b)?;
                    }
                }
                let end = self.here();
                for j in jumps {
                    self.insts[j] = Inst::Jmp(end);
                }
            }
            Node::Repeat { node, min, max, greedy } => {
                for _ in 0..*min {
                    self.node(node)?;
                }
                match max {
                    None => {
                        // L: split body, out; body; jmp L; out:
                        let split = self.push(Inst::Split(0, 0))?;
                        self.node(node)?;
                        self.push(Inst::Jmp(split))?;
                        let out = self.here();
                        self.insts[split] = self.split(split + 1, out, *greedy);
                    }
                    Some(max) => {
                        // Each optional copy: split body, end.
                        let mut splits = Vec::new();
                        for _ in *min..*max {
                            splits.push(self.push(Inst::Split(0, 0))?);
                            self.node(node)?;
                        }
                        let end = self.here();
                        for s in splits {
                            self.insts[s] = self.split(s + 1, end, *greedy);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn split(&self, body: usize, out: usize, greedy: bool) -> Inst {
        if greedy { Inst::Split(body, out) } else { Inst::Split(out, body) }
    }
}

/// The instructions that can consume a match's first character, if the
/// program cannot reach Match, or `.`, without consuming one.
fn first_set(p: &Program) -> Option<Vec<usize>> {
    let mut seen = vec![false; p.insts.len()];
    let mut stack = vec![0];
    let mut out = Vec::new();
    while let Some(pc) = stack.pop() {
        if std::mem::replace(&mut seen[pc], true) {
            continue;
        }
        match p.insts[pc] {
            Inst::Char(_) | Inst::Class(_) => out.push(pc),
            Inst::Any | Inst::Match => return None,
            // An assertion's check is left to the search: past it as if it held.
            Inst::Look(_) | Inst::Save(_) => stack.push(pc + 1),
            Inst::Jmp(x) => stack.push(x),
            Inst::Split(x, y) => {
                stack.push(x);
                stack.push(y);
            }
        }
    }
    Some(out)
}
