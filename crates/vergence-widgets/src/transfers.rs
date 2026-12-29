//! The session's copies and downloads (vergence_protocol::transfers), for an
//! app that does some: its way to the window that lists them all.

use vergence_protocol::Client;
use vergence_protocol::bus::ClientMsg;
use vergence_protocol::transfers::{Act, TRANSFERS};

fn desktop(app_id: &str) -> Option<Client> {
    std::env::var_os(vergence_protocol::BUS_ENV)?;
    Client::connect(app_id).ok().filter(|bus| bus.speaks(TRANSFERS))
}

/// Whether the desktop has such a list: asked once.
pub fn listed(app_id: &str) -> bool {
    static LISTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LISTED.get_or_init(|| desktop(app_id).is_some())
}

/// The window that shows the list, in front.
pub fn show(app_id: &'static str) {
    std::thread::spawn(move || {
        if let Some(mut bus) = desktop(app_id) {
            let _ = bus.request(|serial| ClientMsg::TransferAct { serial, id: 0, act: Act::Show });
        }
    });
}
