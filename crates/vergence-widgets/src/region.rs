//! A region of a window another program fills, for a program's own use
//! (the server's embedded regions, as a web view is one filled by
//! vergence-web).
//!
//! A program keeps a [`Region`] in its state and puts `region_view(&handle)`
//! in its view, as it would a picture. Once the element is laid out the
//! server gives a one-time token for it ([`Region::take_token`], looked for
//! from `Program::woken`); the program hands the token to whoever is to
//! fill the region (a helper process of its own: a video's pictures never
//! pass through the program), and that program joins the region and attaches
//! its pictures there, told the region's size as it changes. The pointer
//! over the region is the filling program's unless something of the
//! window's stands over it ([`crate::Element::over_pages`]).
//!
//! The native road only: on another road the element shows a line saying so.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;

struct Inner {
    id: u32,
    token: Option<String>,
    filled: bool,
}

/// A program's handle on a region of its window; clones are the same region.
#[derive(Clone)]
pub struct Region(Rc<RefCell<Inner>>);

impl Default for Region {
    fn default() -> Region {
        Region::new()
    }
}

impl Region {
    pub fn new() -> Region {
        Region(Rc::new(RefCell::new(Inner {
            id: crate::web::NEXT_REGION.fetch_add(1, Ordering::Relaxed),
            token: None,
            filled: false,
        })))
    }

    pub(crate) fn id(&self) -> u32 {
        self.0.borrow().id
    }

    pub(crate) fn same(&self, other: &Region) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn set_token(&self, token: &str) {
        self.0.borrow_mut().token = Some(token.to_string());
    }

    pub(crate) fn set_filled(&self, filled: bool) {
        self.0.borrow_mut().filled = filled;
    }

    /// The server's token for the region, once: whoever presents it fills
    /// the region. None until the element has been laid out and the server
    /// has answered (the window is woken when it has), and after it is taken.
    pub fn take_token(&self) -> Option<String> {
        self.0.borrow_mut().token.take()
    }

    /// Whether a program fills the region now.
    pub fn filled(&self) -> bool {
        self.0.borrow().filled
    }
}
