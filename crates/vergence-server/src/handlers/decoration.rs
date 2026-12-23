// Title bars for Wayland programs (xdg-decoration-unstable-v1): the server
// draws one for a program that asks for it or leaves it to us, and a program
// that asks to draw its own gets that.
//
// Served here and not by Smithay, whose handler is never told that a program
// destroyed its decoration object. The protocol has that mean "no server-side
// decoration from the next commit on", and it is how Avalonia says it draws
// its own frame: every window starts by asking for ours, and one with a bar
// of its own then destroys the object. Unheard, such a window kept our bar
// around its own.
use smithay::{
    reexports::{
        wayland_protocols::xdg::decoration::zv1::server::{
            zxdg_decoration_manager_v1::{self, ZxdgDecorationManagerV1},
            zxdg_toplevel_decoration_v1::{self, Mode, ZxdgToplevelDecorationV1},
        },
        wayland_server::{
            Client, DataInit, DisplayHandle, New, Resource, WEnum,
            backend::{ClientId, ObjectId},
        },
    },
    wayland::{Dispatch2, GlobalDispatch2, shell::xdg::ToplevelSurface},
};

use crate::Server;

/// The global's data, and each bound manager's: neither holds anything.
pub struct Decorations;

/// A decoration object's window.
pub struct DecorationOf(ToplevelSurface);

/// Which windows have a decoration object, and which gave theirs back.
#[derive(Default)]
pub struct DecorationState {
    asked: std::collections::HashSet<ObjectId>,
    own_frame: std::collections::HashSet<ObjectId>,
}

impl DecorationState {
    pub fn new(display: &DisplayHandle) -> DecorationState {
        display.create_global::<Server, ZxdgDecorationManagerV1, _>(1, Decorations);
        DecorationState::default()
    }

    /// Whether this window gave its decoration back: it draws its whole frame,
    /// and may leave a see-through margin round it, so nothing of ours is
    /// drawn at its edge.
    pub fn draws_own_frame(&self, toplevel: &ToplevelSurface) -> bool {
        self.own_frame.contains(&toplevel.xdg_toplevel().id())
    }

    /// The window is gone.
    pub fn forget(&mut self, toplevel: &ToplevelSurface) {
        let id = toplevel.xdg_toplevel().id();
        self.asked.remove(&id);
        self.own_frame.remove(&id);
    }
}

/// Tell the program the mode. The decoration's own event comes first: it
/// belongs to the configure sent after it.
fn set_mode(object: &ZxdgToplevelDecorationV1, toplevel: &ToplevelSurface, mode: Mode) {
    toplevel.with_pending_state(|s| s.decoration_mode = Some(mode));
    object.configure(mode);
    // Before the window's first commit its first configure carries the mode.
    if toplevel.is_initial_configure_sent() {
        toplevel.send_configure();
    }
}

impl GlobalDispatch2<ZxdgDecorationManagerV1, Server> for Decorations {
    fn bind(
        &self,
        _: &mut Server,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZxdgDecorationManagerV1>,
        data_init: &mut DataInit<'_, Server>,
    ) {
        data_init.init(resource, Decorations);
    }
}

impl Dispatch2<ZxdgDecorationManagerV1, Server> for Decorations {
    fn request(
        &self,
        state: &mut Server,
        _: &Client,
        resource: &ZxdgDecorationManagerV1,
        request: zxdg_decoration_manager_v1::Request,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Server>,
    ) {
        let zxdg_decoration_manager_v1::Request::GetToplevelDecoration { id, toplevel } = request else { return };
        let Some(window) = state.xdg_shell_state.get_toplevel(&toplevel) else {
            resource.post_error(zxdg_toplevel_decoration_v1::Error::Orphaned, "toplevel is already destroyed");
            return;
        };
        if !state.decorations.asked.insert(toplevel.id()) {
            resource.post_error(
                zxdg_toplevel_decoration_v1::Error::AlreadyConstructed,
                "toplevel decoration is already constructed",
            );
            return;
        }
        state.decorations.own_frame.remove(&toplevel.id());
        let object = data_init.init(id, DecorationOf(window.clone()));
        set_mode(&object, &window, Mode::ServerSide);
    }
}

impl Dispatch2<ZxdgToplevelDecorationV1, Server> for DecorationOf {
    fn request(
        &self,
        state: &mut Server,
        _: &Client,
        resource: &ZxdgToplevelDecorationV1,
        request: zxdg_toplevel_decoration_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Server>,
    ) {
        match request {
            zxdg_toplevel_decoration_v1::Request::SetMode { mode: WEnum::Value(mode) } => {
                set_mode(resource, &self.0, mode)
            }
            zxdg_toplevel_decoration_v1::Request::SetMode { .. } => {
                resource.post_error(zxdg_toplevel_decoration_v1::Error::InvalidMode, "invalid decoration mode")
            }
            zxdg_toplevel_decoration_v1::Request::UnsetMode => set_mode(resource, &self.0, Mode::ServerSide),
            zxdg_toplevel_decoration_v1::Request::Destroy if self.0.alive() => {
                state.decorations.own_frame.insert(self.0.xdg_toplevel().id());
                self.0.with_pending_state(|s| s.decoration_mode = Some(Mode::ClientSide));
                if self.0.is_initial_configure_sent() {
                    self.0.send_configure();
                }
            }
            _ => {}
        }
    }

    fn destroyed(&self, state: &mut Server, _: ClientId, _: &ZxdgToplevelDecorationV1) {
        state.decorations.asked.remove(&self.0.xdg_toplevel().id());
    }
}
