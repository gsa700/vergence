//! What waits for the person's yes. No sockets and no secrets here, as in
//! [rules](crate::rules): so every order of events can be tried in a test.
//!
//! One request at a time, whoever asked. It has a number that is never used
//! again; vdm's yes to that number is good for that request, for the connection
//! that made it, once. A request nobody waits for any more keeps its place until
//! vdm has answered it, so a program that asks and gives up over and over sends
//! vdm no more than one at a time.

use crate::rules::Time;

struct Asked<W> {
    number: u64,
    /// The connection, by a number of its own: descriptors are used again.
    client: u64,
    /// The client's number for it.
    reply: u32,
    /// None once nobody waits for it: it may hold a secret.
    what: Option<W>,
    until: Time,
}

pub struct Requests<W> {
    last: u64,
    asked: Option<Asked<W>>,
}

/// To whom an answer goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct To {
    pub client: u64,
    pub reply: u32,
}

/// One given up: vdm is told its number, and who still waits is told too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    pub number: u64,
    pub to: To,
}

impl<W> Asked<W> {
    fn to(&self) -> To {
        To { client: self.client, reply: self.reply }
    }

    fn end(&mut self) -> Ended {
        self.what = None;
        Ended { number: self.number, to: self.to() }
    }
}

impl<W> Requests<W> {
    /// Numbers from this one on: a random one, so that an answer meant for an
    /// earlier service of the same person fits none of this one's.
    pub fn new(from: u64) -> Requests<W> {
        Requests { last: from, asked: None }
    }

    /// The new request's number, or None while another has its place.
    pub fn ask(&mut self, to: To, what: W, until: Time) -> Option<u64> {
        if self.asked.is_some() {
            return None;
        }
        self.last = self.last.wrapping_add(1);
        self.asked = Some(Asked { number: self.last, client: to.client, reply: to.reply, what: Some(what), until });
        Some(self.last)
    }

    /// What that number asks for, while somebody waits for it.
    pub fn waiting(&self, number: u64) -> Option<&W> {
        self.asked.as_ref().filter(|a| a.number == number)?.what.as_ref()
    }

    /// vdm's yes: what to do and for whom, once.
    pub fn granted(&mut self, number: u64) -> Option<(To, W)> {
        self.answered(number).and_then(|a| Some((a.to(), a.what?)))
    }

    /// vdm's no: who is to be told.
    pub fn refused(&mut self, number: u64) -> Option<To> {
        self.answered(number).filter(|a| a.what.is_some()).map(|a| a.to())
    }

    fn answered(&mut self, number: u64) -> Option<Asked<W>> {
        self.asked.take_if(|a| a.number == number)
    }

    /// The connection is gone, or gives up what it asked for.
    pub fn given_up(&mut self, client: u64) -> Option<Ended> {
        self.asked.as_mut().filter(|a| a.what.is_some() && a.client == client).map(Asked::end)
    }

    /// The store is closed.
    pub fn close(&mut self) -> Option<Ended> {
        self.asked.as_mut().filter(|a| a.what.is_some()).map(Asked::end)
    }

    /// It waited too long: vdm did not answer.
    pub fn late(&mut self, now: Time) -> Option<Ended> {
        self.asked.take_if(|a| now >= a.until).filter(|a| a.what.is_some()).map(|mut a| a.end())
    }

    /// When to look at [Requests::late] again.
    pub fn next(&self) -> Option<Time> {
        self.asked.as_ref().map(|a| a.until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: To = To { client: 1, reply: 10 };
    const B: To = To { client: 2, reply: 20 };

    #[test]
    fn a_yes_is_good_once_and_for_the_one_who_asked() {
        let mut r = Requests::new(u64::MAX);
        let n = r.ask(A, "a", 100).unwrap();
        assert!(r.ask(B, "b", 100).is_none(), "one at a time");
        assert!(r.granted(n + 1).is_none());
        assert_eq!(r.granted(n), Some((A, "a")));
        assert!(r.granted(n).is_none() && r.refused(n).is_none());
        let m = r.ask(B, "b", 100).unwrap();
        assert!(m != n && r.granted(n).is_none(), "an answer to an earlier one");
        assert_eq!(r.refused(m), Some(B));
        assert!(r.granted(m).is_none());
    }

    #[test]
    fn one_given_up_keeps_its_place_and_gets_nothing() {
        let mut r = Requests::new(0);
        let n = r.ask(A, "a", 100).unwrap();
        assert!(r.given_up(B.client).is_none());
        assert_eq!(r.given_up(A.client), Some(Ended { number: n, to: A }));
        assert!(r.given_up(A.client).is_none() && r.close().is_none() && r.waiting(n).is_none());
        assert!(r.ask(A, "again", 100).is_none(), "vdm has not answered");
        assert!(r.granted(n).is_none());
        assert!(r.ask(A, "again", 100).is_some());
        assert!(r.close().is_some());
        assert!(r.late(99).is_none() && r.next() == Some(100));
        assert!(r.late(100).is_none(), "nobody to tell");
        let n = r.ask(B, "b", 100).unwrap();
        assert_eq!(r.late(100), Some(Ended { number: n, to: B }));
        assert!(r.granted(n).is_none());
    }

    /// Every order of seven events, against the plain rule: a secret goes out
    /// only for a yes to the newest request, made and not given up since.
    #[test]
    fn in_every_order() {
        const EVENTS: u32 = 7;
        for order in 0..EVENTS.pow(7) {
            let mut r = Requests::new(5);
            // The number and who asked, what has become of it, and every number there was.
            let mut open: Option<(u64, To)> = None;
            let mut held = false;
            let mut numbers = vec![5];
            let mut left = order;
            for _ in 0..7 {
                match left % EVENTS {
                    e @ (0 | 1) => {
                        let to = if e == 0 { A } else { B };
                        let got = r.ask(to, to.client, 100);
                        assert_eq!(got.is_none(), held);
                        if let Some(n) = got {
                            assert!(!numbers.contains(&n));
                            numbers.push(n);
                            (open, held) = (Some((n, to)), true);
                        }
                    }
                    // The newest one's yes; and one for the number before it.
                    2 => {
                        let n = *numbers.last().unwrap();
                        assert_eq!(r.granted(n).map(|(to, _)| (n, to)), open);
                        (open, held) = (None, false);
                    }
                    3 if numbers.len() > 1 => {
                        assert!(r.granted(numbers[numbers.len() - 2]).is_none());
                    }
                    4 => {
                        assert_eq!(r.given_up(A.client).is_some(), open.is_some_and(|(_, to)| to == A));
                        open = open.filter(|(_, to)| *to != A);
                    }
                    5 => {
                        assert_eq!(r.close().is_some(), open.is_some());
                        open = None;
                    }
                    6 => {
                        assert_eq!(r.late(100).is_some(), open.is_some());
                        (open, held) = (None, false);
                    }
                    _ => {}
                }
                left /= EVENTS;
            }
        }
    }
}
