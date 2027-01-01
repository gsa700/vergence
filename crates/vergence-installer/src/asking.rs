//! vdm asked for the install, on a thread of its own: it asks the person in its
//! own prompt, starts the work, and says how far it is. An install that was
//! begun goes on without this window; one opened later reads how far it is.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use vergence_dm::elevate::{self, DECLINED};
use vergence_dm::install::{State, plan::Plan};
use vergence_ui::Waker;

/// What the window hears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    At(State),
    /// The person's no. Nothing was begun.
    Declined,
    /// vdm would not, and why. Nothing was begun.
    Refused(String),
    /// Of the restart that was asked for.
    NoRestart(String),
}

#[derive(Clone, Default)]
pub struct Line {
    news: Arc<Mutex<Vec<News>>>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl Line {
    pub fn heard_by(&self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker);
    }

    fn say(&self, n: News) {
        self.news.lock().unwrap_or_else(|e| e.into_inner()).push(n);
        if let Some(w) = &*self.waker.lock().unwrap_or_else(|e| e.into_inner()) {
            w.wake();
        }
    }

    pub fn take(&self) -> Vec<News> {
        std::mem::take(&mut *self.news.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The prompt, and the work after it.
    pub fn install(&self, plan: Plan) {
        let line = self.clone();
        self.thread(move || {
            let mut begun = false;
            let ended = elevate::install(&plan, |step, of, part, words| {
                begun = true;
                line.say(News::At(State::Step(step, of, part, words)));
            });
            let news = ended.map_or_else(|why| after(why, begun, State::now()), |_| News::At(State::Done));
            let goes_on = matches!(news, News::At(State::Step(..)));
            line.say(news);
            if goes_on {
                line.follow();
            }
        });
    }

    /// Made-up answers, for tests and pictures: the lines to hear.
    pub fn pretend(&self, lines: Vec<String>) {
        let line = self.clone();
        self.thread(move || {
            for l in lines {
                std::thread::sleep(Duration::from_millis(300));
                line.say(match State::parse(&l) {
                    Some(s) => News::At(s),
                    None if l == "declined" => News::Declined,
                    None => News::Refused(l),
                });
            }
        });
    }

    /// One that another window began, or this one before the connection broke.
    pub fn watch(&self) {
        let line = self.clone();
        self.thread(move || line.follow());
    }

    /// To its end, where one runs.
    fn follow(&self) {
        let mut last = None;
        while let Some(now) = State::now() {
            let goes_on = matches!(now, State::Step(..));
            if last.as_ref() != Some(&now) {
                self.say(News::At(now.clone()));
            }
            if !goes_on {
                return;
            }
            last = Some(now);
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// The session's own way: its dialog, which lets the programs close first.
    pub fn restart(&self) {
        use vergence_protocol::bus::{ClientMsg, ServerMsg};
        let line = self.clone();
        self.thread(move || {
            let asked = vergence_protocol::Client::connect("vergence-installer")
                .and_then(|mut c| c.request(|serial| ClientMsg::LogOutDialog { serial }));
            match asked {
                Ok(ServerMsg::Done { .. }) => {}
                Ok(ServerMsg::Error { message, .. }) => line.say(News::NoRestart(message)),
                Ok(_) => line.say(News::NoRestart("the desktop answered out of turn".into())),
                Err(e) => line.say(News::NoRestart(e.to_string())),
            }
        });
    }

    fn thread(&self, work: impl FnOnce() + Send + 'static) {
        if let Err(e) = std::thread::Builder::new().name("asking".into()).spawn(work) {
            self.say(News::Refused(format!("it could not be asked for ({e})")));
        }
    }
}

/// What an ending means that is no success. Where the connection broke, the
/// work may go on: `now` knows.
fn after(why: String, begun: bool, now: Option<State>) -> News {
    match now {
        _ if why == DECLINED => News::Declined,
        Some(s) if begun && why.starts_with("vdm: ") => News::At(s),
        _ if begun => News::At(State::Failed(why)),
        // Not begun, and the disk is as it was.
        _ => News::Refused(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_it_ended() {
        let step = || Some(State::Step(5, 9, 40, "Copying".into()));
        assert_eq!(after(DECLINED.into(), false, None), News::Declined);
        assert_eq!(after("wait 9 s".into(), false, None), News::Refused("wait 9 s".into()));
        assert_eq!(
            after("It is full. Lost.".into(), true, step()),
            News::At(State::Failed("It is full. Lost.".into()))
        );
        // vdm went, and the work did not.
        assert_eq!(after("vdm: end of file".into(), true, step()), News::At(step().unwrap()));
        // Of an install before this one.
        assert!(matches!(after("vdm is not running here".into(), false, Some(State::Done)), News::Refused(_)));
    }
}
