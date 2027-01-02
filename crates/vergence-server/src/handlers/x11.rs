// X11 apps through rootless Xwayland (server milestone 1). Adapted from Smithay's
// anvil (MIT; see LICENSE-smithay.txt), cut down: X windows live in the same Space
// as Wayland windows, are placed centered on the monitor under the pointer, and
// move/resize through the seat (dispatch.rs). Scale: one client scale for all of
// Xwayland (VERGENCE_XWAYLAND_SCALE, default 1) until per-monitor X scaling lands.

use crate::win::Win;
use std::os::unix::io::OwnedFd;

use smithay::{
    desktop::Window,
    utils::{Logical, Rectangle},
    wayland::{
        selection::SelectionTarget,
        xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    },
    xwayland::{
        X11Surface, X11Wm, XwmHandler,
        xwm::{Reorder, ResizeEdge as X11ResizeEdge, WmWindowProperty, XwmId},
    },
};

use crate::{Server, dispatch::ResizeEdge, focus::KeyboardFocus};

impl XWaylandShellHandler for Server {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.xwayland_shell_state
    }
}

/// It asks for static gravity: to stay where it is on the screen, whatever its frame does.
fn keeps_its_place(x: &X11Surface) -> bool {
    use smithay::reexports::x11rb::protocol::xproto::Gravity;
    x.size_hints().and_then(|h| h.win_gravity) == Some(Gravity::STATIC)
}

impl Server {
    pub fn window_for_x11(&self, x: &X11Surface) -> Option<Win> {
        self.space.elements().find(|w| w.x11_surface() == Some(x)).cloned()
    }

    /// Give an X11 window its place: `r` is what shows of it, as everywhere in
    /// the server. A GTK window's shadow is part of its X window and is added
    /// here. Kept, since the shadow's size can change after (none while
    /// maximized) and the picture comes later still (property_notify, known_rect).
    pub fn x11_configure(&mut self, w: &Win, r: Rectangle<i32, Logical>) {
        if let Some(x) = w.x11_surface() {
            self.x11_rects.insert(w.clone(), r);
            let to = r + x.frame_extents();
            // Moved first, then sized: X keeps a window of static gravity where
            // it is on the screen when its frame is moved and sized at once, so
            // LibreOffice slid up in its frame, its menus under our title bar.
            let was = x.last_configure();
            if keeps_its_place(x) && was.loc != to.loc && was.size != to.size {
                let _ = x.configure(Rectangle::new(to.loc, was.size));
            }
            let _ = x.configure(to);
        }
    }

    /// As x11_configure, each size waiting for the window to have drawn the last (a resize by hand).
    pub fn x11_configure_paced(&mut self, w: &Win, r: Rectangle<i32, Logical>) {
        // The two steps of one of static gravity cannot wait on each other.
        if w.x11_surface().is_some_and(keeps_its_place) {
            return self.x11_configure(w, r);
        }
        if let Some(x) = w.x11_surface() {
            self.x11_rects.insert(w.clone(), r);
            let _ = x.configure_with_sync(r + x.frame_extents(), None);
        }
    }

    /// Move an X11 window, its size kept.
    pub fn x11_move(&mut self, w: &Win, to: smithay::utils::Point<i32, Logical>) {
        if w.is_x11() {
            let size = self.x11_rects.get(w).map_or_else(|| w.geometry().size, |r| r.size);
            self.x11_configure(w, Rectangle::new(to, size));
        }
    }

    /// Where a window is, by the size an X11 one was last given: its picture
    /// may still be of the size before.
    pub fn known_rect(&self, w: &Win) -> Option<Rectangle<i32, Logical>> {
        let geo = self.space.element_geometry(w)?;
        Some(self.x11_rects.get(w).map_or(geo, |r| Rectangle::new(geo.loc, r.size)))
    }
}

impl XwmHandler for Server {
    fn xwm_state(&mut self, _xwm: XwmId) -> &mut X11Wm {
        self.xwm.as_mut().unwrap()
    }

    fn new_window(&mut self, _xwm: XwmId, _window: X11Surface) {}
    fn new_override_redirect_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn map_window_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Err(e) = window.set_mapped(true) {
            return tracing::warn!("X11 map: {e}");
        }
        // Where memory had it on this setup (memory.rs), else on a monitor and
        // fitting it (place.rs).
        let asked_size = window.geometry().size;
        let w = Win::from(Window::new_x11_window(window.clone()));
        let remembered = self.remembered_place(&w);
        let rect = remembered.map(|(r, _)| r).unwrap_or_else(|| self.place_x11(&window));
        let loc = rect.loc;
        self.x11_configure(&w, rect);
        tracing::info!(
            "X11 window {:?} {:?} at {:?} ({}, asked {:?})",
            window.title(),
            window.class(),
            rect,
            if remembered.is_some() { "remembered" } else { "placed" },
            asked_size
        );
        self.mapped_at.retain(|w, (t, _)| smithay::utils::IsAlive::alive(w) && t.elapsed().as_secs() < 10);
        // The app's own restore (a move just after mapping) only when memory had nothing.
        if remembered.is_none() {
            self.mapped_at.insert(w.clone(), (std::time::Instant::now(), asked_size));
        }
        self.space.map_element(w.clone(), loc, true);
        if remembered.is_some_and(|(_, max)| max) {
            self.maximize_from(&w, rect);
        }
        self.window_opened(&w);
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        // Menus, tooltips: they place themselves.
        let loc = (window.last_configure() - window.frame_extents()).loc;
        self.space.map_element(Win::from(Window::new_x11_window(window)), loc, true);
    }

    fn unmapped_window(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(w) = self.window_for_x11(&window) {
            if !window.is_override_redirect() {
                self.remember(&w);
            }
            self.x11_rects.remove(&w);
            self.space.unmap_elem(&w);
        }
        if !window.is_override_redirect() {
            let _ = window.set_mapped(false);
        }
    }

    fn destroyed_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn configure_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _reorder: Option<Reorder>,
    ) {
        tracing::debug!("X11 configure request {:?}: x {x:?} y {y:?} w {w:?} h {h:?}", window.title());
        // The X window it asks for, its shadow included.
        let mut asked = window.last_configure();
        if let Some(w) = w {
            asked.size.w = w as i32;
        }
        if let Some(h) = h {
            asked.size.h = h as i32;
        }
        if let Some(x) = x {
            asked.loc.x = x;
        }
        if let Some(y) = y {
            asked.loc.y = y;
        }
        let Some(mapped) = self.window_for_x11(&window) else {
            // Not mapped yet: as asked; place_x11 decides when it maps.
            let _ = window.configure(asked);
            return;
        };
        let asked = asked - window.frame_extents();
        let mut geo = asked;
        // Mapped: from where the server has it, not X's last report (X may not have
        // caught up with our configure; AlbumWall snapped back to 0,0), and never
        // larger than the monitor it is mostly on (AlbumWall restored a saved
        // 1222 x 922 onto the 14"'s 1170 x 658).
        if let Some(g) = self.space.element_geometry(&mapped) {
            geo.loc = g.loc;
        }
        if let Some(room) = self.room_for(&mapped) {
            geo.size = crate::place::fit(geo.size, room, window.min_size());
        }
        // A move just after mapping is the app restoring where it was (Spindle's
        // WindowPlacement sets the position ~60 ms after the window opens): honored
        // if the window then lies wholly on a monitor. Later moves are the server's.
        // On that monitor it gets back the size it asked for when it opened (fitted
        // to the monitor under the pointer then), capped to the new monitor.
        let fresh =
            self.mapped_at.get(&mapped).copied().filter(|(t, _)| t.elapsed() < std::time::Duration::from_millis(1500));
        if let Some((_, asked_size)) = fresh
            && (x.is_some() || y.is_some())
        {
            let titled = self.has_title(&mapped);
            let loc: smithay::utils::Point<i32, Logical> =
                (x.map_or(geo.loc.x, |_| asked.loc.x), y.map_or(geo.loc.y, |_| asked.loc.y)).into();
            let target = [Rectangle::new(loc, asked_size), Rectangle::new(loc, geo.size)]
                .into_iter()
                .find(|r| self.fits_a_monitor(*r, titled));
            if let Some(r) = target {
                tracing::info!("X11 {:?} restores its place {:?}", window.title(), r);
                geo = r;
                self.space.map_element(mapped.clone(), geo.loc, false);
            }
        }
        self.x11_configure(&mapped, geo);
    }

    /// A GTK window's shadow came, went or changed: the X window grows or
    /// shrinks round what shows, which stays as it was given.
    fn property_notify(&mut self, _xwm: XwmId, window: X11Surface, property: WmWindowProperty) {
        if matches!(property, WmWindowProperty::FrameExtents)
            && let Some(w) = self.window_for_x11(&window)
            && let Some(r) = self.x11_rects.get(&w).copied()
        {
            self.x11_configure(&w, r);
        }
    }

    fn configure_notify(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        geometry: Rectangle<i32, Logical>,
        _above: Option<u32>,
    ) {
        if let Some(w) = self.window_for_x11(&window) {
            // Its own places itself (a menu); the others are where they were last put.
            let loc = match self.x11_rects.get(&w) {
                Some(r) => r.loc,
                None => (geometry - window.frame_extents()).loc,
            };
            self.space.map_element(w.clone(), loc, false);
            // Its place now, unless a drag is still going (recorded when it ends).
            if self.input.seat.grab().is_none() && !window.is_override_redirect() {
                self.remember(&w);
            }
        }
    }

    fn maximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(w) = self.window_for_x11(&window)
            && !self.restore.contains_key(&w)
        {
            self.toggle_maximize(&w);
        }
    }

    fn minimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(w) = self.window_for_x11(&window) {
            self.minimize(&w);
        }
    }

    fn unminimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let found = self.shelf.minimized.iter().map(|(w, _)| w).find(|w| w.x11_surface() == Some(&window)).cloned();
        if let Some(w) = found {
            self.unminimize(&w);
        }
    }

    fn unmaximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(w) = self.window_for_x11(&window)
            && self.restore.contains_key(&w)
        {
            self.toggle_maximize(&w);
        }
    }

    fn fullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(w) = self.window_for_x11(&window) {
            if !self.may_cover_the_screen(&w) {
                tracing::info!(
                    "fullscreen: refused for {:?} (not the window with the keyboard)",
                    self.window_title(&w)
                );
                let _ = window.set_fullscreen(false);
                return;
            }
            self.enter_fullscreen(&w, None);
        }
    }

    fn unfullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        match self.window_for_x11(&window) {
            Some(w) => self.leave_fullscreen(&w),
            None => {
                let _ = window.set_fullscreen(false);
            }
        }
    }

    fn resize_request(&mut self, _xwm: XwmId, window: X11Surface, button: u32, edge: X11ResizeEdge) {
        tracing::info!("X11 resize request {:?}: button {button} edge {edge:?}", window.title());
        let Some(w) = self.window_for_x11(&window) else { return };
        let edges = match edge {
            X11ResizeEdge::Top => ResizeEdge::TOP,
            X11ResizeEdge::Bottom => ResizeEdge::BOTTOM,
            X11ResizeEdge::Left => ResizeEdge::LEFT,
            X11ResizeEdge::Right => ResizeEdge::RIGHT,
            X11ResizeEdge::TopLeft => ResizeEdge::TOP_LEFT,
            X11ResizeEdge::TopRight => ResizeEdge::TOP_RIGHT,
            X11ResizeEdge::BottomLeft => ResizeEdge::BOTTOM_LEFT,
            X11ResizeEdge::BottomRight => ResizeEdge::BOTTOM_RIGHT,
        };
        self.grab_request(&w, Some(edges));
    }

    fn move_request(&mut self, _xwm: XwmId, window: X11Surface, button: u32) {
        tracing::info!("X11 move request {:?}: button {button}", window.title());
        if let Some(w) = self.window_for_x11(&window) {
            self.grab_request(&w, None);
        }
    }

    fn allow_selection_access(&mut self, xwm: XwmId, _selection: SelectionTarget) -> bool {
        // Only the focused X window reads the clipboard.
        matches!(
            self.seat.get_keyboard().and_then(|k| k.current_focus()),
            Some(KeyboardFocus::X11(x)) if x.xwm_id() == Some(xwm)
        )
    }

    fn send_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_type: String, fd: OwnedFd) {
        // (Not offered to X11, but asked for all the same.)
        if vergence_protocol::window::own_kind(&mime_type) {
            return;
        }
        // A native client's clipboard or primary selection (native.rs), else a Wayland client's.
        let native = match self.selection_owner(selection) {
            Some(crate::native::ClipOwner::Native(c)) => Some(c),
            Some(crate::native::ClipOwner::Server(text)) => return crate::native::write_clip_text(text, fd),
            Some(crate::native::ClipOwner::Picture(png)) => {
                return crate::native::write_clip_picture(png, &mime_type, fd);
            }
            Some(crate::native::ClipOwner::Remote(conn)) => return self.remote_clip_paste(conn, &mime_type, fd),
            _ => None,
        };
        if let Some(c) = native {
            self.native_selection_send(selection, c, mime_type, fd);
        } else if let Err(e) = self.selection_from_wayland(selection, mime_type, fd) {
            tracing::warn!("X11 {selection:?} request: {e}");
        }
    }

    fn new_selection(&mut self, xwm: XwmId, selection: SelectionTarget, mut mime_types: Vec<String>) {
        mime_types.retain(|k| !vergence_protocol::window::own_kind(k));
        // Only an X window with the keyboard sets a selection for the rest of
        // the desktop (security pass, Dec 2026, finding 4a: a program in the
        // background must not choose what the next middle click pastes into
        // a shell); reads have the same rule (allow_selection_access).
        let focused = matches!(
            self.seat.get_keyboard().and_then(|k| k.current_focus()),
            Some(KeyboardFocus::X11(x)) if x.xwm_id() == Some(xwm)
        );
        if !focused {
            // X now routes reads of it to that program: what the server held
            // for X11 (an X window's selection from before) can no longer be
            // read from X safely, so it goes (second security pass, Dec 2026,
            // finding 1).
            if self.selection_owner(selection) == Some(crate::native::ClipOwner::X11) {
                self.selection_clear(selection);
                self.native_selection_offer(selection, Vec::new());
            }
            return tracing::debug!("X11 {selection:?} set from the background; not passed on");
        }
        self.selection_set(selection, mime_types.clone(), crate::native::ClipOwner::X11);
        self.native_selection_offer(selection, mime_types);
    }

    fn cleared_selection(&mut self, _xwm: XwmId, selection: SelectionTarget) {
        // Only X11's own: a native client's selection stays when X11 lets go of its copy.
        if self.selection_owner(selection) == Some(crate::native::ClipOwner::X11) {
            self.selection_clear(selection);
            self.native_selection_offer(selection, Vec::new());
        }
    }

    fn disconnected(&mut self, _xwm: XwmId) {
        tracing::warn!("Xwayland's window manager connection closed");
        self.xwm = None;
    }
}
