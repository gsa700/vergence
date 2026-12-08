// The Bluetooth page (Bluetooth, step 1): the radio on or off, and nothing
// else yet. desktop.toml `[network] bluetooth` ("on" or "off"); the server's
// network.rs sees the change within two seconds and asks vdm, which as root
// turns the radio (vergence-dm's bluetooth.rs). Shown only where the machine
// has a Bluetooth radio.
//
// Until the setting is first used the switch shows the radio as the system
// has it, and nothing is changed: someone who set Bluetooth up by other means
// keeps it. Pairing and connecting devices is a later step, and the page says so.

use super::*;

impl App {
    /// The radio as the kernel has it now (anyone may read it).
    pub fn bluetooth_read(&mut self) {
        self.bluetooth = vergence_dm::bluetooth::state();
    }

    /// What the setting says, if it has been used.
    fn bluetooth_setting(&self) -> Option<bool> {
        match self.desktop.get("network")?.get("bluetooth")?.as_str()?.trim().to_ascii_lowercase().as_str() {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        }
    }

    pub fn bluetooth_set(&mut self, on: bool) {
        self.save_table("network", |t| {
            t.insert("bluetooth".into(), if on { "on" } else { "off" }.into());
        });
        self.bluetooth_read();
        // The server turns the radio within a couple of seconds (network.rs):
        // looked at again a few times, so the line under the switch follows.
        let mail = self.mail.clone();
        std::thread::spawn(move || {
            for _ in 0..4 {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                if !mail.send(Message::BluetoothRead) {
                    return;
                }
            }
        });
    }

    pub fn bluetooth_page(&self) -> Element<Message> {
        let radio = self.bluetooth;
        let wanted = self.bluetooth_setting();
        let on = wanted.unwrap_or_else(|| radio.is_some_and(|r| r.on()));
        let now = bluetooth_words(wanted, radio);
        self.page_layout(
            "Bluetooth",
            "The radio for wireless mice, keyboards and headphones.",
            vec![
                self.group(None, vec![setting("Bluetooth", &now, switch(on, Message::Bluetooth).name("Bluetooth"))]),
                self.group(Some("Devices"), vec![setting(
                    "Pairing is not here yet",
                    "Vergence cannot pair or connect a Bluetooth device yet. With nothing to use it, turning Bluetooth off saves a little battery.",
                    space(),
                )]),
            ],
        )
    }
}

/// The line under the switch: how the radio is, beside what was asked of it.
pub fn bluetooth_words(wanted: Option<bool>, radio: Option<vergence_dm::bluetooth::Radio>) -> String {
    let Some(r) = radio else { return "This computer has no Bluetooth radio.".into() };
    match (wanted, r.on()) {
        (Some(true), false) if r.held_off => "Off: turned off by the computer's own switch or key.".into(),
        (None, false) if r.held_off => "Off: turned off by the computer's own switch or key.".into(),
        (Some(true), false) => "Turning on…".into(),
        (Some(false), true) => "Turning off…".into(),
        (_, true) => "On.".into(),
        (_, false) => "Off.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_dm::bluetooth::Radio;

    #[test]
    fn the_words_under_the_switch() {
        let on = Some(Radio { off: false, held_off: false });
        let off = Some(Radio { off: true, held_off: false });
        let held = Some(Radio { off: false, held_off: true });
        assert_eq!(bluetooth_words(None, on), "On.");
        assert_eq!(bluetooth_words(None, off), "Off.");
        assert_eq!(bluetooth_words(Some(true), on), "On.");
        assert_eq!(bluetooth_words(Some(false), off), "Off.");
        // Asked, and the server has not got to it yet.
        assert_eq!(bluetooth_words(Some(false), on), "Turning off…");
        assert_eq!(bluetooth_words(Some(true), off), "Turning on…");
        assert_eq!(bluetooth_words(Some(true), held), "Off: turned off by the computer's own switch or key.");
        assert_eq!(bluetooth_words(Some(false), held), "Off.");
        assert_eq!(bluetooth_words(None, None), "This computer has no Bluetooth radio.");
    }
}
