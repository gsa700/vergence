//! A long copy, move or archive while it runs: its words and its bar, for
//! the strip in FileView's window, and a small window of its own for the
//! desktop, whose own window is under every other.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use vergence_scene::Rect;
use vergence_widgets::{
    Align, Element, Length, Program, Theme, Waker, Window, button, column, drawing, files, label, panel, row,
};

use crate::ops::Progress;

/// How long the desktop's work runs before its window opens: most is done
/// sooner, and a window that only flashes tells nothing.
pub(crate) const SHOW_AFTER: Duration = Duration::from_millis(700);

/// What is going on, and how far it is. A deletion has no size to go by: its
/// words alone.
pub(crate) fn said(words: &str, p: &Progress) -> String {
    let (done, total) = (p.done.load(Relaxed), p.total.load(Relaxed));
    if p.waiting.load(Relaxed) {
        return format!("{words} · waiting for the drive");
    }
    if total == 0 {
        return words.to_string();
    }
    let words = if p.paused.load(Relaxed) { format!("{words} · paused") } else { words.to_string() };
    format!("{words} · {:.0}% · {} of {}", part(p) * 100.0, files::size_words(done), files::size_words(total))
}

fn part(p: &Progress) -> f32 {
    (p.done.load(Relaxed) as f32 / p.total.load(Relaxed).max(1) as f32).clamp(0.0, 1.0)
}

/// The bar, as wide as its place.
pub(crate) fn bar<M: 'static>(p: &Progress) -> Element<M> {
    let part = part(p);
    drawing(move |scene, _, r: Rect, t: &Theme| {
        let r = Rect::new(r.x, r.y + (r.h - 6.0) / 2.0, r.w, 6.0);
        scene.fill_rounded(r, 3.0, t.line);
        scene.fill_rounded(Rect::new(r.x, r.y, r.w * part, r.h), 3.0, t.accent);
    })
    .height(Length::Fixed(16.0))
}

/// What the window shows, kept by the program whose work it is.
pub(crate) struct Shown {
    words: String,
    progress: Arc<Progress>,
    over: bool,
    waker: Option<Waker>,
}

pub(crate) type ShownRef = Rc<RefCell<Shown>>;

/// Looked at again; closed if `over`.
pub(crate) fn tell(s: &ShownRef, over: bool) {
    let mut s = s.borrow_mut();
    s.over |= over;
    if let Some(w) = &s.waker {
        w.wake();
    }
}

/// The window. It asks before it closes with the work going on, as FileView's
/// does: the desktop's own window is not asked at a logout, which would end
/// the work without a word.
pub(crate) struct Going {
    app_id: String,
    shown: ShownRef,
    pub(crate) closing: crate::asking::Closing,
}

impl Going {
    pub(crate) fn new(app_id: &str, words: &str, progress: Arc<Progress>) -> Going {
        let shown = Shown { words: words.into(), progress, over: false, waker: None };
        Going { app_id: app_id.into(), shown: Rc::new(RefCell::new(shown)), closing: crate::asking::Closing::or_hide() }
    }

    pub(crate) fn shown(&self) -> ShownRef {
        self.shown.clone()
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Msg {
    Stop,
}

impl Program for Going {
    type Message = Msg;

    fn title(&self) -> String {
        self.shown.borrow().words.clone()
    }

    fn app_id(&self) -> String {
        self.app_id.clone()
    }

    /// Named, so that the dock has it (a dialog without is nobody's there), as
    /// the desktop's: with no entry, it has nothing started again at a login.
    fn role(&self) -> String {
        "going".into()
    }

    fn waker(&mut self, waker: Waker) {
        self.shown.borrow_mut().waker = Some(waker);
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        if self.closing.agreed() {
            self.shown.borrow().progress.stop.store(true, Relaxed);
        }
        // Put away, not closed: it is asked again when the session ends.
        if self.closing.hidden() {
            window.minimize();
        }
        // Over with the question still open: that one is answered first.
        if self.shown.borrow().over && !self.closing.asking() {
            window.close();
        }
        true
    }

    fn close_asked(&mut self, window: &mut Window) -> bool {
        let s = self.shown.borrow();
        s.over || self.closing.may(&self.app_id, &s.words, &s.waker, window)
    }

    fn view(&self, _: &Theme) -> Element<Msg> {
        let s = self.shown.borrow();
        let now = s.progress.now.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let stop = button(label("Stop")).name("Stop");
        // Pressed once: it ends at the next file or block.
        let stop = if s.progress.stop.load(Relaxed) { stop } else { stop.on_press(Msg::Stop) };
        let lines = column(vec![
            label(said(&s.words, &s.progress)).weight(600).elide().width(Length::FILL),
            bar(&s.progress).width(Length::FILL),
            row(vec![label(now).dim().elide_middle().width(Length::FILL), stop])
                .spacing(8.0)
                .align(Align::Center)
                .width(Length::FILL),
        ]);
        panel(lines.spacing(8.0).width(Length::FILL)).padding(20.0).width(Length::FILL)
    }

    fn update(&mut self, _: Msg, window: &mut Window) {
        self.shown.borrow().progress.stop.store(true, Relaxed);
        window.redraw();
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: false,
            min: (420.0, 112.0),
            alone: true,
            ..Default::default()
        }
    }
}
