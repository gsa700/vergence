// Based on Smithay's smallvil example (MIT; see LICENSE-smithay.txt), adapted for Vergence.
use crate::wake::InsertMarked;
use crate::win::Win;
use std::{ffi::OsString, sync::Arc};

use smithay::{
    desktop::{PopupManager, Space},
    input::{Seat, SeatState},
    reexports::{
        calloop::{EventLoop, Interest, LoopSignal, Mode, PostAction, generic::Generic},
        wayland_server::{
            Display, DisplayHandle,
            backend::{ClientData, ClientId, DisconnectReason},
        },
    },
    utils::Logical,
    wayland::{
        compositor::{CompositorClientState, CompositorState},
        output::OutputManagerState,
        selection::data_device::DataDeviceState,
        shell::xdg::XdgShellState,
        shm::ShmState,
        socket::ListeningSocketSource,
    },
};

/// Where a virtual output sits in the nested window, for mapping the pointer (1c).
pub struct OutputRegion {
    /// Its part of the host window, in window pixels.
    pub window: smithay::utils::Rectangle<f64, smithay::utils::Physical>,
    /// Its left edge in the server's logical space.
    pub logical_x: f64,
    pub scale: f64,
}

pub struct Server {
    pub start_time: std::time::Instant,
    pub socket_name: OsString,
    /// The session's own name (`1`, `2`, ...: bus.rs), which names its bus,
    /// remote and D-Bus sockets; apart from the Wayland socket's name.
    pub session_name: String,
    pub display_handle: DisplayHandle,

    pub space: Space<Win>,
    pub loop_signal: LoopSignal,

    // Smithay State
    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub shm_state: ShmState,
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Server>,
    pub data_device_state: DataDeviceState,
    /// The primary selection (bus v61; primary-selection-unstable-v1).
    pub primary_selection_state: smithay::wayland::selection::primary_selection::PrimarySelectionState,
    pub viewporter_state: smithay::wayland::viewporter::ViewporterState,
    pub fractional_scale_manager_state: smithay::wayland::fractional_scale::FractionalScaleManagerState,
    pub cursor_shape_manager_state: smithay::wayland::cursor_shape::CursorShapeManagerState,
    /// A trackpad's pinch and hold for outside apps (zwp-pointer-gestures-v1; gestures.rs).
    pub pointer_gestures_state: smithay::wayland::pointer_gestures::PointerGesturesState,
    /// The gesture under way (gestures.rs).
    pub gestures: crate::gestures::Gestures,
    pub xwayland_shell_state: smithay::wayland::xwayland_shell::XWaylandShellState,
    /// Xwayland's window manager, once Xwayland is ready.
    pub xwm: Option<smithay::xwayland::X11Wm>,
    pub xdisplay: Option<u32>,
    /// Xwayland has been started in this session (it is not stopped again
    /// before the session ends: that would close the X11 applications).
    pub xwayland_started: bool,
    /// Xwayland's client scale, and the XSETTINGS thread's channel: a poke
    /// republishes (settings.rs, when settings.toml changes).
    pub x_scale: f64,
    pub xsettings_tx: Option<std::sync::mpsc::Sender<()>>,
    pub decorations: crate::handlers::decoration::DecorationState,
    /// The xdg-dialog protocol: GTK's and Qt's modal hint (window styles
    /// milestone 1; style.rs reads the hint).
    pub xdg_dialog_state: smithay::wayland::shell::xdg::dialog::XdgDialogState,
    /// Title bars: per-window ids for damage tracking (decor.rs).
    pub decor: std::collections::HashMap<Win, crate::decor::Decor>,
    /// Windows on the native protocol, by (bus client, window id) (native.rs).
    pub natives: std::collections::HashMap<(u32, u32), Win>,
    /// Native windows' pointer focus and keymaps sent (native.rs).
    pub native_input: crate::native::NativeInput,
    /// The seat and what carries out its decisions (dispatch.rs).
    pub input: crate::dispatch::Dispatch,
    /// The volume keys' level display, as a notification of the server's own (sound.rs).
    pub volume_note: u32,
    /// Where maximized windows go back to.
    pub restore: std::collections::HashMap<Win, smithay::utils::Rectangle<i32, Logical>>,
    /// Snapping (snap.rs): the choices, the aim of a drag, the snapped windows.
    pub snap: crate::snap::Snap,
    /// Dialogs going with their parents, a modal one's flash (dialogs.rs).
    pub dialogs: crate::dialogs::Dialogs,
    /// Windows tinted with the wallpaper behind them (tint.rs): the switch, and what each was told.
    pub tint_on: bool,
    pub tints: crate::tint::Tints,
    /// Scales set by `vctl scale` for tests, by connector: as if chosen in
    /// the settings app, but never saved (testing method).
    pub scale_test: std::collections::HashMap<String, f64>,
    /// Full-screen windows and where each was before (fullscreen.rs).
    pub fullscreen: std::collections::HashMap<Win, smithay::utils::Rectangle<i32, Logical>>,
    /// The last press on a title bar, for double-click to maximize.
    /// Monitors (connector names) still to capture for the control socket's `shot`.
    pub shot_pending: Vec<String>,
    /// Windows whose own picture is still to save for `vctl picture`, and
    /// the name each is saved under (headless milestone 1, step 4).
    pub picture_pending: Vec<(Win, String)>,
    /// Screenshots asked for, taken on the next frame, and the files each
    /// goes to (capture.rs); while one is drawn, the window it takes alone
    /// and whether the password prompt is left out.
    pub capture_pending: Vec<(crate::capture::Request, Vec<std::path::PathBuf>)>,
    pub capture_only: Option<Win>,
    pub capturing: bool,
    /// Super+Shift+4's picker, while open (capture.rs).
    pub capture_pick: Option<crate::capture::Pick>,
    /// The last screenshot's floating thumbnail (capture.rs).
    pub capture_shot: Option<crate::capture::Shot>,
    /// Super+Shift+5's bar (capture.rs).
    pub capture_bar: Option<crate::capture::Bar>,
    /// The camera pointer's picture while a window is picked, by scale.
    pub camera: Option<(u64, smithay::backend::renderer::element::memory::MemoryRenderBuffer, (i32, i32))>,
    /// Other programs' screenshots through the portal (portal_shot.rs).
    pub portal_shots: crate::portal_shot::PortalShots,
    /// The last files named for screenshots (their names count as taken).
    pub capture_given: Vec<std::path::PathBuf>,
    /// Actions sent to native windows by their meaning, and their answers
    /// (Contract 3, meaning milestone 1; native.rs).
    pub acts: crate::native::Acts,
    /// What changed in the windows' meaning, for readers to follow
    /// (meaning milestone 1, step 2; meaning.rs).
    pub meaning_log: crate::meaning::MeaningLog,
    /// Agents' grants, the person's questions, the agent tile (agents.rs).
    pub agents: crate::agents::Agents,
    /// The magnifier (zoom.rs).
    pub zoom: crate::zoom::Zoom,
    /// Screens filled for a meter to read (measure.rs).
    pub measure: crate::measure::Measure,
    /// The colorimeter, and how long the screens have been on (meter.rs).
    pub meter: crate::meter::Meter,
    /// Windows drawn from their scenes (scenes.rs).
    pub scenes: crate::scenes::Scenes,
    /// Windows' pictures (thumbs.rs), and those still to save for `vctl
    /// thumb`: the window, the room's side in pixels, the name.
    pub thumbs: crate::thumbs::Thumbs,
    /// The dock's window picker, open (picker.rs).
    pub picker: Option<crate::picker::Picker>,
    /// The overview, Super+Tab, open (overview.rs).
    pub overview: Option<crate::overview::Overview>,
    /// The windows moved aside by a click on the desktop (aside.rs).
    pub aside: crate::aside::Aside,
    pub thumb_pending: Vec<(Win, i32, String)>,
    /// The desktop font for title text (None: titles without text).
    pub title_font: Option<crate::text::TextFont>,
    /// The frost's shader program (look milestone 1, step 3), compiled the
    /// first time a bar is frosted; None inside when the renderer cannot
    /// frost (software drawing, or the shader failed): bars are then solid.
    pub frost: Option<(crate::backdrop::Ctx, Option<smithay::backend::renderer::gles::GlesTexProgram>)>,
    /// The shade's shader program (backdrop.rs, SHADE_SHADER), as the frost's.
    pub shade: Option<(crate::backdrop::Ctx, Option<smithay::backend::renderer::gles::GlesTexProgram>)>,
    /// The rounded corners' shader program (look milestone 1, step 7), as the frost's.
    pub round: Option<(crate::backdrop::Ctx, Option<smithay::backend::renderer::gles::GlesTexProgram>)>,
    /// Wayland windows already placed (place.rs: on their first sized commit).
    pub placed: std::collections::HashSet<Win>,
    /// When X11 windows were mapped (a move soon after is the app restoring its place).
    /// ... and the size the app asked for then (before fitting).
    pub mapped_at: std::collections::HashMap<Win, (std::time::Instant, smithay::utils::Size<i32, Logical>)>,
    /// What each X11 window was last given: its visible part (x11_configure).
    pub x11_rects: std::collections::HashMap<Win, smithay::utils::Rectangle<i32, Logical>>,
    /// linux-dmabuf (DRM backend): apps' GPU buffers.
    /// Where windows were, per monitor setup (memory.rs).
    pub memory: crate::memory::Memory,
    /// The wallpaper and its desktop.toml watch (wallpaper.rs).
    pub wallpaper: Option<crate::wallpaper::Wallpaper>,
    /// The desktop menu while it is open (menu.rs).
    pub menu: Option<crate::menu::OpenMenu>,
    pub dmabuf: Option<(smithay::wayland::dmabuf::DmabufState, smithay::wayland::dmabuf::DmabufGlobal)>,
    /// The process exit status (control.rs: 75 = restart me).
    pub exit_code: i32,
    /// This server made the control socket (and removes it on exit).
    pub control_owned: bool,
    /// The session bus (bus.rs).
    pub bus: crate::bus::Bus,
    pub remote: crate::remote::Remotes,
    /// A screen recording, while one runs (recording.rs).
    pub recording: crate::recording::Recording,
    /// Programs sharing a screen through the portal (screencast.rs).
    pub casts: crate::screencast::Casts,
    /// The D-Bus edge (dbus.rs).
    pub dbus: crate::dbus::DBus,
    /// MPRIS players on the session bus, and the one Now Playing (nowplaying.rs).
    pub nowplaying: crate::nowplaying::NowPlaying,
    /// The screens' brightness (brightness.rs).
    pub brightness: crate::brightness::Brightness,
    /// The desktop settings (settings.rs).
    pub settings: crate::settings::SettingsState,
    /// Notifications on screen (notify.rs).
    pub notes: crate::notify::Notifications,
    /// Live tiles on the dock and the open card (tiles.rs).
    pub tiles: crate::tiles::Tiles,
    /// The lock screen (lock.rs; VDM milestone 1).
    pub lock: crate::lock::Lock,
    /// The log out dialog (session_dialog.rs).
    pub session_dialog: crate::session_dialog::SessionDialog,
    /// The login screen, in greeter mode (greeter.rs).
    pub greeter: crate::greeter::Greeter,
    /// The elevation prompt, while vdm has one asked (elevate.rs).
    pub elevate: crate::elevate::Elevate,
    /// How each output's scale was found (displays.rs), by output name, and the
    /// `[displays]` settings last applied.
    pub scale_notes: std::collections::HashMap<String, crate::displays::Scales>,
    pub displays: crate::displays::DisplaysConfig,
    /// The shelf: its settings and its picture (shelf.rs).
    pub shelf: crate::shelf::Shelf,
    /// Session restore: what is running, as recorded (session.rs).
    pub resume: crate::session::Session,
    /// The applications popup (launcher.rs).
    pub launcher: crate::launcher::Launcher,
    /// A window's app menu, if open (app settings milestone 1).
    pub app_menu: crate::appmenu::AppMenu,
    /// Apps not ours with a title bar style of their own: desktop.toml
    /// `[app."<id>"] bar-style` (app settings milestone 1), true for light.
    pub app_bars: std::collections::HashMap<String, bool>,
    /// Applications being force-quit: asked with SIGTERM, killed if still there (forcequit.rs).
    pub quitting: std::collections::HashMap<String, Vec<u32>>,
    /// Asked whether they are alive and not answered yet, since when: native
    /// clients by bus id, Wayland clients by their id (forcequit.rs).
    pub alive_asked: std::collections::HashMap<u32, std::time::Instant>,
    /// The portal's open file dialogs and the windows they belong to (portal.rs).
    pub portal: crate::portal::Portal,
    /// A drag between native windows (drag.rs).
    pub native_drag: Option<crate::drag::NativeDrag>,
    /// The windows Super+D put out of the way (desktop.rs).
    pub desktop_hidden: Vec<crate::win::Win>,
    pub pinged: std::collections::HashMap<smithay::reexports::wayland_server::backend::ClientId, std::time::Instant>,
    /// Touch panels and the fingers on them (touch.rs).
    pub touch: crate::touch::Touch,
    /// Mice and touchpads, kept to be given the settings again when they change (pointer.rs).
    pub pointer_devices: Vec<smithay::reexports::input::Device>,
    /// Every keyboard, for its lock lights (pointer.rs `update_lock_lights`).
    pub keyboard_devices: Vec<smithay::reexports::input::Device>,
    /// Touch panels present, by name (look milestone 1: a screen with one
    /// gets the Large size of controls when its setting is Automatic).
    pub touch_panels: Vec<String>,
    /// The input devices and the kinds this machine has had (inputs.rs).
    pub inputs: crate::inputs::Inputs,
    /// The drive list (drives.rs; drives milestone 1).
    pub drives: crate::drives::Drives,
    /// Copies and downloads, and whose turn it is at a drive (transfers.rs).
    pub transfers: crate::transfers::Transfers,
    /// The "no network cable" notification while it is shown (network.rs).
    pub network_note: Option<u32>,
    /// The "Wayland applications are off" notification while it is shown
    /// (shelf.rs `start_entry`): a program of another desktop asked for.
    pub wayland_off_note: Option<u32>,
    /// Every GPU on the seat as probed at start (gpus.rs; `vctl gpus`).
    pub gpus: Vec<crate::gpus::GpuInfo>,
    /// The idle clock, screens off and sleep (energy.rs).
    pub energy: crate::energy::Energy,
    /// What the person waits for: input to the VBlank that showed its answer (latency.rs).
    pub latency: crate::latency::Latency,
    /// The battery running out: its cards and what is done (low_battery.rs).
    pub low_battery: crate::low_battery::LowBattery,
    pub popups: PopupManager,

    pub seat: Seat<Self>,
    /// The nested window's outputs, left to right (1c).
    pub regions: Vec<OutputRegion>,
    pub window_px: smithay::utils::Size<i32, smithay::utils::Physical>,
    /// Stage 2: the DRM backend and the libseat session (None when nested).
    pub backend: Option<crate::drm::Backend>,
    pub session: Option<smithay::backend::session::libseat::LibSeatSession>,
    pub loop_handle: smithay::reexports::calloop::LoopHandle<'static, Server>,
    /// The pointer image: themed shapes at each output's scale, or a client's surface.
    pub pointer_image: crate::cursor::Pointer,
    pub hand: crate::native::Hand,
    /// Drawing on change (wake.rs): an event-loop source ran since idle
    /// screens were last looked at.
    pub changed: bool,
    /// How often every screen was asked drawn in full (redraw_all), for
    /// the tests: what changes one strip of one window should not add to it.
    pub full_redraws: u64,
    /// The earliest moment something drawn from the clock changes by itself
    /// (wake.rs `redraw_at`), asked while building frames.
    pub redraw_at: Option<std::time::Instant>,
    /// The moment a timer is set for, to draw at `redraw_at` (one at a time).
    pub redraw_armed: Option<std::time::Instant>,
}

impl Server {
    pub fn new(event_loop: &mut EventLoop<'static, Self>, display: Display<Self>) -> Self {
        let start_time = std::time::Instant::now();

        let dh = display.handle();

        // Here we initialize implementations of some wayland protocols
        // Some of them require us to implement traits on the Server state,
        // you can find those implementations in the `crate::handlers` module

        // Initialize protocols needed for displaying windows
        let compositor_state = CompositorState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let shm_state = ShmState::new::<Self>(&dh, vec![]);
        let popups = PopupManager::default();

        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);

        // Data device is responsible for clipboard and drag-and-drop
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        let primary_selection_state =
            smithay::wayland::selection::primary_selection::PrimarySelectionState::new::<Self>(&dh);

        // Vergence (server milestone 1b): apps draw natively at a fractional scale.
        // wp-fractional-scale-v1 tells each surface the scale to draw at; wp-viewporter
        // lets it hand over a buffer of that many pixels for its logical size.
        let viewporter_state = smithay::wayland::viewporter::ViewporterState::new::<Self>(&dh);
        let fractional_scale_manager_state =
            smithay::wayland::fractional_scale::FractionalScaleManagerState::new::<Self>(&dh);
        // Apps name the pointer shape they want (wp-cursor-shape-v1); the server draws it
        // from the theme at each monitor's scale, so it is the same size everywhere.
        let cursor_shape_manager_state = smithay::wayland::cursor_shape::CursorShapeManagerState::new::<Self>(&dh);
        // A trackpad's pinch and hold for outside apps, as other desktops give them (gestures.rs).
        let pointer_gestures_state = smithay::wayland::pointer_gestures::PointerGesturesState::new::<Self>(&dh);
        // X11 apps: Xwayland ties its X windows to Wayland surfaces with xwayland-shell-v1.
        let xwayland_shell_state = smithay::wayland::xwayland_shell::XWaylandShellState::new::<Self>(&dh);
        // Title bars by the server for apps that ask (decor.rs).
        let decorations = crate::handlers::decoration::DecorationState::new(&dh);
        let xdg_dialog_state = smithay::wayland::shell::xdg::dialog::XdgDialogState::new::<Self>(&dh);

        // A seat is a group of keyboards, pointer and touch devices.
        // A seat typically has a pointer and maintains a keyboard focus and a pointer focus.
        let mut seat_state = SeatState::new();
        let mut seat: Seat<Self> = seat_state.new_wl_seat(&dh, "winit");

        // Notify clients that we have a keyboard, for the sake of the example we assume that keyboard is always present.
        // You may want to track keyboard hot-plug in real compositor.
        // Key repeat: GNOME's 500 ms / 30 a second until the settings load
        // (settings.rs apply_key_repeat; the settings app's Keyboard page).
        // It was 200 ms, smallvil's: held keys doubled letters.
        seat.add_keyboard(
            Default::default(),
            crate::settings::REPEAT_DELAY as i32,
            crate::settings::REPEAT_RATE as i32,
        )
        .unwrap();

        // Notify clients that we have a pointer (mouse)
        // Here we assume that there is always pointer plugged in
        seat.add_pointer();
        seat.add_touch();

        // A space represents a two-dimensional plane. Windows and Outputs can be mapped onto it.
        //
        // Windows get a position and stacking order through mapping.
        // Outputs become views of a part of the Space and can be rendered via Space::render_output.
        let space = Space::default();

        // The Wayland layer's socket, for programs of other desktops, when
        // the settings leave it on ([wayland] enabled): our own programs need
        // none. Empty when off.
        let socket_name = Self::init_wayland(display, event_loop);

        // Get the loop signal, used to stop the event loop
        let loop_signal = event_loop.get_signal();

        Self {
            start_time,
            display_handle: dh,

            space,
            loop_signal,
            socket_name,
            session_name: String::new(),

            compositor_state,
            xdg_shell_state,
            shm_state,
            output_manager_state,
            seat_state,
            data_device_state,
            primary_selection_state,
            viewporter_state,
            fractional_scale_manager_state,
            cursor_shape_manager_state,
            pointer_gestures_state,
            gestures: Default::default(),
            xwayland_shell_state,
            xwm: None,
            xdisplay: None,
            xwayland_started: false,
            x_scale: 1.0,
            xsettings_tx: None,
            decorations,
            xdg_dialog_state,
            decor: Default::default(),
            natives: Default::default(),
            native_input: Default::default(),
            input: Default::default(),
            volume_note: 0,
            restore: Default::default(),
            snap: Default::default(),
            fullscreen: Default::default(),
            scale_test: Default::default(),
            dialogs: Default::default(),
            tint_on: true,
            tints: Default::default(),
            shot_pending: Vec::new(),
            picture_pending: Vec::new(),
            capture_pending: Vec::new(),
            capture_only: None,
            capturing: false,
            capture_pick: None,
            capture_shot: None,
            capture_bar: None,
            camera: None,
            portal_shots: Default::default(),
            capture_given: Vec::new(),
            acts: Default::default(),
            meaning_log: Default::default(),
            agents: Default::default(),
            zoom: Default::default(),
            measure: Default::default(),
            meter: Default::default(),
            scenes: Default::default(),
            thumbs: Default::default(),
            picker: None,
            overview: None,
            aside: Default::default(),
            thumb_pending: Vec::new(),
            title_font: crate::text::TextFont::load(),
            frost: None,
            round: None,
            shade: None,
            placed: Default::default(),
            mapped_at: Default::default(),
            x11_rects: Default::default(),
            dmabuf: None,
            memory: crate::memory::Memory::load(),
            wallpaper: None,
            menu: None,
            exit_code: 0,
            control_owned: false,
            bus: Default::default(),
            remote: Default::default(),
            recording: Default::default(),
            casts: Default::default(),
            dbus: Default::default(),
            nowplaying: Default::default(),
            brightness: Default::default(),
            settings: Default::default(),
            notes: Default::default(),
            tiles: Default::default(),
            lock: Default::default(),
            session_dialog: Default::default(),
            greeter: Default::default(),
            elevate: Default::default(),
            scale_notes: Default::default(),
            displays: {
                crate::displays::settle();
                crate::displays::load()
            },
            shelf: crate::shelf::Shelf::load(),
            resume: Default::default(),
            launcher: Default::default(),
            app_menu: Default::default(),
            app_bars: crate::decor::app_bars(),
            quitting: Default::default(),
            alive_asked: Default::default(),
            portal: Default::default(),
            native_drag: None,
            desktop_hidden: Vec::new(),
            pinged: Default::default(),
            pointer_devices: Vec::new(),
            keyboard_devices: Vec::new(),
            touch_panels: Vec::new(),
            inputs: Default::default(),
            drives: Default::default(),
            transfers: Default::default(),
            network_note: None,
            wayland_off_note: None,
            gpus: Vec::new(),
            touch: Default::default(),
            energy: crate::energy::Energy::new(),
            latency: Default::default(),
            low_battery: Default::default(),
            popups,
            seat,
            regions: Vec::new(),
            window_px: (1, 1).into(),
            backend: None,
            session: None,
            loop_handle: event_loop.handle(),
            pointer_image: crate::cursor::Pointer::load(),
            hand: Default::default(),
            changed: false,
            full_redraws: 0,
            redraw_at: None,
            redraw_armed: None,
        }
    }

    fn init_wayland(display: Display<Server>, event_loop: &mut EventLoop<'static, Self>) -> OsString {
        let loop_handle = event_loop.handle();
        let socket_name = if wayland_wanted() {
            Self::open_wayland_socket(&loop_handle).unwrap_or_default()
        } else {
            OsString::new()
        };
        Self::init_display(display, &loop_handle);
        socket_name
    }

    /// The Wayland socket, the next free `wayland-N`: programs of other
    /// desktops connect there. None if it could not be made.
    fn open_wayland_socket(loop_handle: &smithay::reexports::calloop::LoopHandle<'static, Server>) -> Option<OsString> {
        let listening_socket = match ListeningSocketSource::new_auto() {
            Ok(l) => l,
            Err(e) => {
                tracing::warn!("Wayland: no socket: {e}");
                return None;
            }
        };
        let socket_name = listening_socket.socket_name().to_os_string();
        tracing::info!("Wayland: on, {}", socket_name.to_string_lossy());
        loop_handle
            .insert_marked(listening_socket, move |client_stream, _, state| {
                // Inside the callback, you should insert the client into the display.
                //
                // You may also associate some data with the client when inserting the client.
                // Who connected, from the kernel, kept with the client (control::peer_creds).
                let peer = crate::control::peer_creds(&client_stream);
                state
                    .display_handle
                    .insert_client(client_stream, Arc::new(ClientState { peer, ..Default::default() }))
                    .unwrap();
            })
            .expect("Failed to init the wayland event source.");
        Some(socket_name)
    }

    /// The Wayland display's own events, Wayland socket or not: Xwayland
    /// is a client of it through a socket of its own.
    fn init_display(display: Display<Server>, loop_handle: &smithay::reexports::calloop::LoopHandle<'static, Server>) {
        loop_handle
            .insert_marked(Generic::new(display, Interest::READ, Mode::Level), |_, display, state| {
                // Safety: we don't drop the display
                unsafe {
                    display.get_mut().dispatch_clients(state).unwrap();
                }
                Ok(PostAction::Continue)
            })
            .unwrap();
    }
}

/// desktop.toml's `[x11] enabled`: whether X11 applications are to run (through
/// Xwayland). Off unless it says true, and never while the Wayland layer is
/// off (Xwayland is part of it).
pub fn x11_wanted() -> bool {
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    switch_in(&text, "x11", false) && switch_in(&text, "wayland", true)
}

/// desktop.toml's `[wayland] enabled`: whether the Wayland layer is on, for
/// programs of other desktops (Settings > Windows). On unless it says false.
pub fn wayland_wanted() -> bool {
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    switch_in(&text, "wayland", true)
}

/// `[<table>] enabled` in desktop.toml's text, else `default`.
pub fn switch_in(text: &str, table: &str, default: bool) -> bool {
    text.parse::<toml::Table>()
        .ok()
        .and_then(|t| t.get(table).and_then(|x| x.get("enabled")).and_then(|v| v.as_bool()))
        .unwrap_or(default)
}

impl Server {
    /// The settings changed: Xwayland is started if X11 applications are now
    /// wanted and it has not been (turning it off waits for the next session).
    pub fn x11_follow(&mut self) {
        self.wayland_follow();
        if !self.xwayland_started && x11_wanted() {
            tracing::info!("Xwayland: turned on in the settings");
            self.xwayland_started = true;
            self.start_xwayland(|| ());
        }
    }

    /// The settings changed: the Wayland socket opens at once if the layer is
    /// now wanted, for programs started from then on (turning it off waits
    /// for the next session: programs already on it would lose their
    /// windows).
    pub fn wayland_follow(&mut self) {
        if !self.socket_name.is_empty() || !wayland_wanted() || crate::greeter() {
            return;
        }
        if let Some(name) = Self::open_wayland_socket(&self.loop_handle) {
            // Told to each program started from now on (main.rs
            // spawn_child): the server's own environment is left as it is,
            // its other threads may be reading it.
            crate::wayland_for_children(&name);
            tracing::info!("Wayland: turned on in the settings");
            self.socket_name = name;
            // Its "turn them on" card has been answered.
            if let Some(id) = self.wayland_off_note.take() {
                self.notify_close(crate::notify::Origin::Server, id);
            }
        }
    }

    /// Rootless Xwayland for X11 apps. When it is ready: its window manager, the
    /// X default pointer, DISPLAY for children, then `ready` (starts the first app).
    pub fn start_xwayland(&mut self, ready: impl FnOnce() + 'static) {
        use smithay::xwayland::{X11Wm, XWayland, XWaylandEvent};
        // FreeBSD has no abstract sockets: the /tmp/.X11-unix socket only.
        let spawned = XWayland::spawn(
            &self.display_handle,
            None,
            std::iter::empty::<(String, String)>(),
            std::iter::empty::<String>(),
            cfg!(target_os = "linux"),
            std::process::Stdio::null(),
            std::process::Stdio::inherit(),
            |_| (),
        );
        let (xwayland, client) = match spawned {
            Ok(x) => x,
            Err(e) => {
                tracing::warn!("Xwayland not started: {e}");
                return ready();
            }
        };
        let dh = self.display_handle.clone();
        let mut ready = Some(ready);
        let res = self.loop_handle.insert_marked(xwayland, move |event, _, state| match event {
            XWaylandEvent::Ready { x11_socket, display_number } => {
                // One scale for all X clients: the densest monitor's (or a number from
                // VERGENCE_XWAYLAND_SCALE), so X apps draw sharp there and are scaled
                // down elsewhere (xsettings.rs).
                let densest =
                    state.space.outputs().map(|o| o.current_scale().fractional_scale()).fold(1.0_f64, f64::max);
                let scale = match std::env::var("VERGENCE_XWAYLAND_SCALE").ok().as_deref() {
                    None | Some("max") => densest,
                    Some(v) => v.parse::<f64>().ok().filter(|s| *s > 0.0).unwrap_or(densest),
                };
                {
                    use smithay::wayland::compositor::CompositorHandler;
                    state.client_compositor_state(&client).set_client_scale(scale);
                }
                // Xwayland bound the outputs before it had a client scale; an empty
                // state change re-sends them in its pixels (14": 3840 wide, not 1170).
                for o in state.space.outputs() {
                    o.change_current_state(None, None, None, None);
                }
                match X11Wm::start_wm(state.loop_handle.clone(), &dh, x11_socket, client.clone()) {
                    Ok(mut wm) => {
                        let px = (state.pointer_image.size_points() as f64 * scale).round() as u32;
                        if let Some((pixels, w, h, hx, hy)) = state.pointer_image.x_default(px)
                            && let Err(e) = wm.set_cursor(&pixels, (w, h).into(), (hx, hy).into())
                        {
                            tracing::warn!("Xwayland default pointer: {e}");
                        }
                        state.xwm = Some(wm);
                    }
                    Err(e) => tracing::warn!("Xwayland window manager: {e}"),
                }
                state.xdisplay = Some(display_number);
                state.x_scale = scale;
                state.xsettings_tx = Some(crate::xsettings::publish(
                    display_number,
                    scale,
                    state.pointer_image.size_points(),
                    &state.pointer_image.theme_name,
                ));
                // Told to each program started from now on (main.rs
                // env_for_children): the server's own environment is left as
                // it is, its other threads may be reading it.
                crate::env_for_children("DISPLAY", Some(std::ffi::OsStr::new(&format!(":{display_number}"))));
                // Avalonia takes its scale from Xft.dpi; its env factors MULTIPLY
                // that (AVALONIA_GLOBAL_SCALE_FACTOR=3.28 gave 10.77).
                crate::env_for_children("AVALONIA_GLOBAL_SCALE_FACTOR", None);
                crate::env_for_children("AVALONIA_SCREEN_SCALE_FACTORS", None);
                tracing::info!("Xwayland ready on DISPLAY=:{display_number}, X client scale {scale}");
                if let Some(r) = ready.take() {
                    r();
                }
            }
            XWaylandEvent::Error => {
                tracing::warn!("Xwayland failed to start");
                if let Some(r) = ready.take() {
                    r();
                }
            }
        });
        if let Err(e) = res {
            tracing::warn!("Xwayland event source: {e}");
        }
    }
}

/// Data associated with a wayland client that connects to Server.
/// One instance of this type per client.
#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
    /// Its process's user and process ids, read from the socket at accept.
    pub peer: Option<crate::control::Peer>,
}

/// A Wayland client's user and process ids, as read when it connected
/// (never the Wayland library's get_credentials, which is uid 0 and pid 0
/// off Linux). None for a client the server did not accept on its socket.
pub fn client_peer(client: &smithay::reexports::wayland_server::Client) -> Option<crate::control::Peer> {
    client.get_data::<ClientState>()?.peer
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}
