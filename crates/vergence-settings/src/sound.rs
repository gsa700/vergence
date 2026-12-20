//! The Sound page (Page::Sound): the outputs, their volume and mute, the
//! default, a test tone (vergence-sound).
//! The app's skeleton (the Program impl, the page list and routing, shared
//! state and helpers) is in main.rs.

use super::*;

/// The settings window's timer for reading the outputs again while a new
/// default output is on its way.
pub const SOUND_TIMER: u64 = 0x736e6466;
pub const SOUND_SETTLE_EVERY: std::time::Duration = std::time::Duration::from_millis(100);
const SOUND_SETTLE_FOR: std::time::Duration = std::time::Duration::from_secs(3);

impl App {
    /// The sound system and its outputs, read again.
    pub(crate) fn sound_read(&mut self) {
        if self.sound.is_none() {
            self.sound = vergence_sound::open();
        }
        self.sound_outputs = self.sound.as_mut().and_then(|s| s.outputs().ok()).unwrap_or_default();
    }

    /// A change to the sound system, then the outputs read again; a refusal
    /// goes to the status line in words.
    fn sound_do(&mut self, change: impl FnOnce(&mut dyn vergence_sound::Sound) -> std::io::Result<()>) {
        let Some(s) = self.sound.as_mut() else { return };
        match change(s.as_mut()) {
            Ok(()) => self.status.clear(),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                // FreeBSD's default output (hw.snd.default_unit) is root's;
                // the helper says why it could not do it.
                self.status = format!("Choosing the output: {e}");
            }
            Err(e) => self.status = format!("Sound: {e}"),
        }
        self.sound_read();
    }

    pub(crate) fn sound_page(&self) -> Element<Message> {
        let title = "Sound";
        let about = "Where sound goes, and how loud. A program that does not choose plays to the default output.";
        let Some(system) = self.sound.as_ref().map(|s| s.system()) else {
            #[cfg(target_os = "linux")]
            let why = if vergence_sound::pipewire_running() {
                "PipeWire manages sound on this machine. Vergence will speak to it in a later milestone; until then, use its own tools."
            } else {
                "No sound system Vergence knows was found."
            };
            #[cfg(not(target_os = "linux"))]
            let why = "No sound system Vergence knows was found.";
            return self.page_layout(title, about, vec![self.group(None, vec![setting(why, "", space())])]);
        };
        // The output in use, with its controls; the others one line each under
        // "Other outputs", closed (all of them open was busy; the device in
        // use is what matters).
        let mut groups = Vec::new();
        let label_for = |o: &vergence_sound::Output| {
            // The system's name lives in Advanced, unless two outputs share a
            // name here: then it is how they are told apart.
            if self.sound_outputs.iter().filter(|x| x.name == o.name).count() > 1 {
                o.detail.clone()
            } else {
                String::new()
            }
        };
        if let Some(o) = self.sound_outputs.iter().find(|o| o.default) {
            let (vol_id, mute_id, tone_id) = (o.id.clone(), o.id.clone(), o.id.clone());
            let twin = label_for(o);
            let volume = if o.locked {
                setting(
                    "Volume",
                    "Fixed at full: the music goes out untouched. Set the level on the device it plays into.",
                    space(),
                )
            } else if o.adjustable {
                setting(
                    "Volume",
                    &format!("{}%", o.volume),
                    slider(0.0, 100.0, o.volume as f32, move |v| Message::SoundVolume(vol_id.clone(), v))
                        .step(1.0)
                        .width(Length::Fixed(220.0))
                        .name(&format!("{} volume", o.name)),
                )
            } else {
                setting("Volume", "Set on the monitor or device itself.", space())
            };
            let mut rows = vec![
                setting(
                    "Sound goes here",
                    if twin.is_empty() { "Programs that do not choose play here." } else { twin.as_str() },
                    space(),
                ),
                volume,
            ];
            // A locked output has no mute either: the device's own knob does it.
            if !o.locked {
                rows.push(setting(
                    "Mute",
                    "",
                    switch(o.muted, move |on| Message::SoundMute(mute_id.clone(), on))
                        .name(&format!("Mute {}", o.name)),
                ));
            }
            // A digital output's own rate: for a receiver that does not
            // follow the source's (the session's sound server fixes it;
            // vergence-server's soundserver.rs).
            if vergence_sound::digital(&o.id) {
                let rate = self.sound_rates().into_iter().find(|(id, _)| *id == o.id).map(|(_, r)| r);
                let mut names = vec!["Follow the source".to_string()];
                names.extend(vergence_sound::FIXED_RATES.iter().map(|r| rate_name(*r)));
                let chosen =
                    rate.and_then(|r| vergence_sound::FIXED_RATES.iter().position(|x| *x == r)).map_or(0, |i| i + 1);
                let rate_id = o.id.clone();
                rows.push(setting(
                    "Rate",
                    "For a receiver that plays only at its own rate. Sound at other rates is converted to the one \
                     chosen. Changing it stops the sound for a moment.",
                    choice(names, Some(chosen), move |i| Message::SoundRate(rate_id.clone(), i))
                        .width(Length::Fixed(180.0))
                        .name(&format!("{} rate", o.name)),
                ));
            }
            rows.push(setting(
                "Test sound",
                "A short tone, quiet.",
                button(label("Play").size(12.0))
                    .padding(Padding::hv(4.0, 12.0))
                    .on_press(Message::SoundTone(tone_id))
                    .name(&format!("Test {}", o.name)),
            ));
            groups.push(self.group(Some(&o.name), rows));
        }
        let others: Vec<Element<Message>> = self
            .sound_outputs
            .iter()
            .filter(|o| !o.default)
            .map(|o| {
                let id = o.id.clone();
                setting(
                    &o.name,
                    &label_for(o),
                    button(label("Use this").size(12.0))
                        .padding(Padding::hv(4.0, 12.0))
                        .on_press(Message::SoundDefault(id))
                        .name(&format!("Use {}", o.name)),
                )
            })
            .collect();
        if !others.is_empty() {
            let title = format!("Other outputs ({})", others.len());
            groups.push(self.disclosure("sound-others", &title, others));
        }
        if groups.is_empty() {
            groups.push(self.group(None, vec![setting("No outputs", system, space())]));
        }
        // The devices as the system names them.
        let mut raw = vec![setting("Sound system", "", label(system).dim())];
        for o in &self.sound_outputs {
            raw.push(setting(&o.name, &format!("{} ({})", o.detail, o.id), space()));
        }
        groups.push(self.advanced("sound", raw));
        groups.push(self.status_line());
        self.page_layout(title, about, groups)
    }

    /// The digital outputs given a rate of their own (desktop.toml [sound] rates).
    fn sound_rates(&self) -> Vec<(String, u32)> {
        let items = self.desktop.get("sound").and_then(|s| s.get("rates")).and_then(|r| r.as_array());
        vergence_sound::parse_rates(items.into_iter().flatten().filter_map(|v| v.as_str()))
    }

    /// The default shown is id, or another than before (a card's port
    /// chosen becomes an output of another name).
    fn sound_default_is(&self, id: &str, before: Option<&str>) -> bool {
        let now = self.sound_outputs.iter().find(|o| o.default).map(|o| o.id.as_str());
        now == Some(id) || now != before
    }

    /// The outputs read again while a new default is on its way; true while
    /// it is still awaited (read again after SOUND_SETTLE_EVERY), up to
    /// SOUND_SETTLE_FOR.
    pub(crate) fn sound_settle(&mut self) -> bool {
        let Some((id, before, at)) = self.sound_wanted.take() else { return false };
        self.sound_read();
        if !self.sound_default_is(&id, before.as_deref()) && at.elapsed() < SOUND_SETTLE_FOR {
            self.sound_wanted = Some((id, before, at));
        }
        self.sound_wanted.is_some()
    }

    /// This page's messages, as main.rs's handle routes them here.
    pub(crate) fn sound_message(&mut self, m: Message) {
        match m {
            Message::SoundVolume(id, v) => self.sound_do(|s| s.set_volume(&id, v.round() as u8)),
            Message::SoundMute(id, on) => self.sound_do(|s| s.set_muted(&id, on)),
            Message::SoundDefault(id) => {
                let before = self.sound_outputs.iter().find(|o| o.default).map(|o| o.id.clone());
                self.sound_do(|s| s.set_default(&id));
                // PipeWire's session manager makes the choice the default a
                // moment after the sound server answers: until the list
                // shows it, it is read again on a timer (sound_settle).
                if !self.sound_default_is(&id, before.as_deref()) {
                    self.sound_wanted = Some((id, before, std::time::Instant::now()));
                }
            }
            // Kept in desktop.toml; the session's sound server sees the file
            // change and gives the output its rate.
            Message::SoundRate(id, choice) => {
                let mut rates = self.sound_rates();
                rates.retain(|(i, _)| *i != id);
                if let Some(rate) = choice.checked_sub(1).and_then(|i| vergence_sound::FIXED_RATES.get(i)) {
                    rates.push((id, *rate));
                }
                self.save(|d| {
                    let sound = d.entry("sound").or_insert_with(|| toml::Value::Table(toml::Table::new()));
                    let Some(sound) = sound.as_table_mut() else { return };
                    if rates.is_empty() {
                        sound.remove("rates");
                    } else {
                        let items = rates.iter().map(|(i, r)| toml::Value::String(format!("{i}={r}"))).collect();
                        sound.insert("rates".into(), toml::Value::Array(items));
                    }
                });
            }
            Message::SoundTone(id) => {
                // 1.5 s of tone on its own thread (the window keeps answering),
                // through a sound system of its own.
                std::thread::spawn(move || {
                    if let Some(mut s) = vergence_sound::open() {
                        let _ = s.tone(&id, 2, &[1, 2]);
                    }
                });
            }
            _ => {}
        }
    }
}

/// A rate as people say it: "44.1 kHz", "96 kHz".
fn rate_name(rate: u32) -> String {
    if rate % 1000 == 0 { format!("{} kHz", rate / 1000) } else { format!("{:.1} kHz", rate as f64 / 1000.0) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rates_as_people_say_them() {
        let names: Vec<String> = vergence_sound::FIXED_RATES.iter().map(|r| super::rate_name(*r)).collect();
        assert_eq!(names, ["44.1 kHz", "48 kHz", "88.2 kHz", "96 kHz", "176.4 kHz", "192 kHz"]);
    }
}
