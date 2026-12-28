//! Each monitor's colors corrected by its own profile (color milestone 1).
//!
//! The profile is what vergence-calibrate measured, kept by the monitor's
//! identity in ~/.config/vergence/color. What to do with the colors is
//! vergence-color's; here a graphics chip is given it, as the curves and the
//! matrix it puts every pixel through on the way out (DRM's DEGAMMA_LUT, CTM
//! and GAMMA_LUT). Nothing is drawn differently and nothing takes longer;
//! screenshots, recordings and Remote have the colors as drawn, for they are
//! shown on other screens.
//!
//! A chip keeps these until told otherwise, whoever draws: a server with no
//! profile for a screen clears what the last one left there (the login screen
//! after a session).

use std::io::Read;

use smithay::reexports::drm::control::{
    AtomicCommitFlags, Device as _, RawResourceHandle, atomic::AtomicModeReq, crtc, property,
};
use std::os::fd::{AsFd, AsRawFd};
use vergence_color::{Correction, Matrix, Panel};
use vergence_protocol::bus::{ErrorCode, ServerMsg};

use crate::Server;

/// One monitor's.
#[derive(Default)]
pub struct Colors {
    by: Option<Correction>,
    /// Shown as they are all the same, to compare (`ClientMsg::Correct`).
    off: bool,
    /// Corrected while filled for a meter too, to check what the correction does.
    filled: bool,
    /// Whether the chip has the correction. None: not known (nothing told it
    /// yet, or another program had the screens).
    on: Option<bool>,
}

impl Colors {
    /// With the profile kept for the monitor `id`, if there is one.
    pub fn of(id: &str, screen: &str) -> Colors {
        let by = kept(id).unwrap_or_else(|why| {
            tracing::warn!("{screen}: its color profile is not used: {why}");
            None
        });
        if by.is_some() {
            tracing::info!("{screen}: its colors are corrected by its profile");
        }
        Colors { by, ..Default::default() }
    }

    /// Settings' switch for this screen, as it is remembered.
    pub fn switched(&mut self, on: bool) {
        self.off = !on;
    }

    /// Another program had the screens, or they were set up again.
    pub fn unknown(&mut self) {
        self.on = None;
    }

    fn wanted(&self, measuring: bool) -> bool {
        self.by.is_some() && !self.off && (!measuring || self.filled)
    }

    /// Before each frame: the chip told, if it does something else now.
    pub fn follow(
        &mut self,
        dev: &smithay::backend::drm::DrmDevice,
        crtc: crtc::Handle,
        measuring: bool,
        screen: &str,
    ) {
        if !measuring {
            self.filled = false;
        }
        let want = self.wanted(measuring);
        if self.on == Some(want) {
            return;
        }
        // Once: a chip that refuses is not asked at every frame.
        self.on = Some(want);
        match tell(dev, crtc, self.by.as_ref().filter(|_| want)) {
            Ok(how) => tracing::debug!("{screen}: color correction {}", if want { how } else { "off" }),
            Err(why) if want => {
                tracing::warn!("{screen}: its colors cannot be corrected: {why}");
                (self.by, self.on) = (None, Some(false));
            }
            Err(why) => tracing::debug!("{screen}: no color correction to clear: {why}"),
        }
    }
}

/// The correction by the profile kept for a monitor. None where there is none.
fn kept(id: &str) -> Result<Option<Correction>, String> {
    // The login screen is nobody's session: no one's profiles.
    let Some(settings) = vergence_config::user_path().filter(|_| !crate::greeter()) else { return Ok(None) };
    let path = settings.with_file_name("color").join(vergence_color::file_name(id));
    let mut bytes = Vec::new();
    match std::fs::File::open(&path) {
        Ok(f) => f.take(2 << 20).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let panel = Panel::read(&bytes).map_err(|why| format!("{}: {why}", path.display()))?;
    Ok(Some(Correction::of(&panel)))
}

/// A CRTC's color properties, and the points its curves have.
#[derive(Default)]
struct Has {
    first: Option<property::Handle>,
    first_points: usize,
    matrix: Option<property::Handle>,
    second: Option<property::Handle>,
    second_points: usize,
    /// Those that do something now: all there is to clear.
    busy: Vec<property::Handle>,
}

fn has(dev: &smithay::backend::drm::DrmDevice, crtc: crtc::Handle) -> std::io::Result<Has> {
    let mut has = Has::default();
    let all = dev.get_properties(crtc)?;
    let (handles, values) = all.as_props_and_values();
    for (h, v) in handles.iter().zip(values) {
        // No chip has more; a number from nowhere asks for no memory.
        let points = (*v).min(1 << 20) as usize;
        let info = dev.get_property(*h)?;
        let name = info.name().to_str();
        if *v != 0 && matches!(name, Ok("DEGAMMA_LUT" | "CTM" | "GAMMA_LUT")) {
            has.busy.push(*h);
        }
        match name {
            Ok("DEGAMMA_LUT") => has.first = Some(*h),
            Ok("DEGAMMA_LUT_SIZE") => has.first_points = points,
            Ok("CTM") => has.matrix = Some(*h),
            Ok("GAMMA_LUT") => has.second = Some(*h),
            Ok("GAMMA_LUT_SIZE") => has.second_points = points,
            _ => {}
        }
    }
    Ok(has)
}

/// Gives the chip a correction, or none. In words, what it was given.
fn tell(
    dev: &smithay::backend::drm::DrmDevice,
    crtc: crtc::Handle,
    by: Option<&Correction>,
) -> Result<&'static str, String> {
    let has = has(dev, crtc).map_err(|e| format!("the graphics chip does not say what it can do: {e}"))?;
    let mut set: Vec<(property::Handle, Option<Blob>)> = Vec::new();
    let mut how = "on";
    let blob = |bytes: Vec<u8>| Blob::new(dev, &bytes).map(Some).map_err(|e| format!("its tables were not taken: {e}"));
    match (by, &has) {
        // Most screens: nothing was asked of the chip, and nothing is.
        (None, h) if h.busy.is_empty() => return Ok("off"),
        (None, h) => set.extend(h.busy.iter().map(|p| (*p, None))),
        (
            Some(by),
            Has { first: Some(f), matrix: Some(m), second: Some(s), first_points: 2.., second_points: 2.., .. },
        ) => {
            let t = by.tables(has.first_points, has.second_points);
            set.push((*f, blob(curves([&t.first, &t.first, &t.first]))?));
            set.push((*m, blob(matrix(&t.matrix))?));
            set.push((*s, blob(curves([&t.second[0], &t.second[1], &t.second[2]]))?));
        }
        (Some(by), Has { second: Some(s), second_points: 2.., .. }) => {
            how = "on, white and grays alone";
            let [r, g, b] = by.curves_alone(has.second_points);
            set.push((*s, blob(curves([&r, &g, &b]))?));
            set.extend([has.first, has.matrix].into_iter().flatten().map(|p| (p, None)));
        }
        _ => return Err("its graphics chip has no such controls".into()),
    }
    let id = |b: &Option<Blob>| b.as_ref().map_or(0, |b| u64::from(b.id));
    let done = if dev.is_atomic() {
        // All at once, so that no frame is shown half corrected.
        let mut req = AtomicModeReq::new();
        for (p, b) in &set {
            req.add_raw_property(RawResourceHandle::from(crtc), *p, id(b));
        }
        dev.atomic_commit(AtomicCommitFlags::empty(), req)
    } else {
        set.iter().try_for_each(|(p, b)| dev.set_property(crtc, *p, id(b)))
    };
    done.map(|()| how).map_err(|e| format!("its graphics chip refused: {e}"))
}

/// `struct drm_color_lut`, a point each: red, green, blue and two spare bytes.
fn curves(of: [&[u16]; 3]) -> Vec<u8> {
    let points = of[0].iter().zip(of[1]).zip(of[2]);
    points.flat_map(|((r, g), b)| [*r, *g, *b, 0]).flat_map(u16::to_ne_bytes).collect()
}

/// `struct drm_color_ctm`: 32.32 bits, the sign in the highest, not two's
/// complement.
fn matrix(m: &Matrix) -> Vec<u8> {
    let number = |v: &f64| {
        let size = (v.abs().min(1e6) * 4_294_967_296.0).round() as u64;
        if *v < 0.0 { size | 1 << 63 } else { size }
    };
    m.iter().flatten().map(number).flat_map(u64::to_ne_bytes).collect()
}

/// Bytes the kernel holds for a property. Let go once told: the screen's
/// state keeps what it uses.
struct Blob {
    id: u32,
    fd: std::os::fd::OwnedFd,
}

/// `struct drm_mode_create_blob` and `_destroy_blob`. By hand: the drm crate
/// takes a blob only as a type of one size, and a chip's curves are as long as
/// the chip says.
#[repr(C)]
struct CreateBlob {
    data: u64,
    length: u32,
    id: u32,
}

unsafe extern "C" {
    fn ioctl(fd: std::ffi::c_int, request: std::ffi::c_ulong, ...) -> std::ffi::c_int;
}

impl Blob {
    fn new(dev: &impl AsFd, bytes: &[u8]) -> std::io::Result<Blob> {
        const CREATE: std::ffi::c_ulong = 0xC010_64BD;
        let fd = dev.as_fd().try_clone_to_owned()?;
        let mut ask = CreateBlob { data: bytes.as_ptr() as u64, length: bytes.len() as u32, id: 0 };
        // SAFETY: the structure this request takes, naming bytes that outlive the call.
        if unsafe { ioctl(fd.as_raw_fd(), CREATE, &mut ask as *mut CreateBlob) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Blob { id: ask.id, fd })
    }
}

impl Drop for Blob {
    fn drop(&mut self) {
        const DESTROY: std::ffi::c_ulong = 0xC004_64BE;
        // SAFETY: the structure this request takes is the one number.
        unsafe { ioctl(self.fd.as_raw_fd(), DESTROY, &mut self.id as *mut u32) };
    }
}

impl Server {
    /// `ClientMsg::Correct`.
    pub fn correct_asked(&mut self, client: u32, serial: u32, screen: &str, on: bool, filled: bool) {
        let measuring = self.measure.on(screen);
        let done = if self.session_locked() || crate::greeter() {
            Err((ErrorCode::Denied, "the screen is locked".to_string()))
        } else {
            let b = self.backend.as_mut();
            b.map_or(Err("there is no such screen".into()), |b| b.correct(screen, on, filled, measuring))
                .map_err(|why| (ErrorCode::Failed, why))
        };
        self.bus_send(
            client,
            match done {
                Ok(()) => ServerMsg::Done { serial },
                Err((code, message)) => ServerMsg::Error { serial, code, message },
            },
        );
    }
}

impl Colors {
    /// As asked; the caller has the chip follow. The profile is read again: a
    /// new one may just have been kept.
    pub fn ask(&mut self, id: &str, on: bool, filled: bool) -> Result<(), String> {
        if on {
            self.by = Some(kept(id)?.ok_or("there is no profile for this screen: it has not been measured")?);
            self.on = None;
        } else if matches!(kept(id), Ok(None)) {
            // Removed: nothing to go back to, whatever the switch says later.
            self.by = None;
        }
        (self.off, self.filled) = (!on, on && filled);
        Ok(())
    }

    /// Whether the chip took the correction, once it was asked to follow.
    pub fn refused(&self) -> bool {
        !self.off && self.by.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_the_kernel_has_them() {
        assert_eq!(curves([&[1, 2], &[3, 4], &[5, 65535]]).len(), 16);
        let words: Vec<u16> =
            curves([&[1, 2], &[3, 4], &[5, 65535]]).as_chunks::<2>().0.iter().map(|b| u16::from_ne_bytes(*b)).collect();
        assert_eq!(words, [1, 3, 5, 0, 2, 4, 65535, 0]);
        let m = matrix(&[[1.0, -0.5, 0.0], [0.0; 3], [0.0; 3]]);
        let numbers: Vec<u64> = m.as_chunks::<8>().0.iter().map(|b| u64::from_ne_bytes(*b)).collect();
        assert_eq!(numbers[..3], [1 << 32, 1 << 63 | 1 << 31, 0]);
        assert_eq!(m.len(), 72);
        assert_eq!(std::mem::size_of::<CreateBlob>(), 16);
    }

    #[test]
    fn a_meter_sees_the_screen_as_it_is_unless_it_asks() {
        let mut lights = vergence_color::srgb_lights();
        lights[0][0] += 0.01;
        let line: Vec<f64> = (0..9).map(|i| f64::from(i) / 8.0).collect();
        let panel = Panel { lights, curves: [line.clone(), line.clone(), line], nits: None };
        let mut c = Colors { by: Some(Correction::of(&panel)), ..Default::default() };
        assert!(c.wanted(false) && !c.wanted(true));
        c.filled = true;
        assert!(c.wanted(true));
        c.off = true;
        assert!(!c.wanted(true) && !c.wanted(false));
        assert!(!Colors::default().wanted(false));
    }
}
