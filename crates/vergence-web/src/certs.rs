//! Certificates a person accepted: a site whose certificate no authority
//! vouches for (a router's or a server's own, made by itself), names another
//! site, or has run out. WebKit refuses its page; the program shows why, and
//! the person may accept that very certificate for that host. Accepted, it
//! is kept (as PEM, with its host and fingerprint) and allowed again each
//! time the service starts; a different certificate on the same host is
//! refused again, which is the attack this guards against.
//!
//! WebKit has no way to take an allowance back while it runs: a certificate
//! removed here is refused again when the service next starts.

use std::ffi::{CStr, CString};
use std::path::Path;

use crate::ffi::GPointer;
use crate::platform::lib;

/// GTlsCertificateFlags, as WebKit tells them.
pub const UNKNOWN_CA: u32 = 1;
pub const BAD_IDENTITY: u32 = 2;
pub const NOT_ACTIVATED: u32 = 4;
pub const EXPIRED: u32 = 8;
pub const REVOKED: u32 = 16;
pub const INSECURE: u32 = 32;

/// The most certificates kept, and the longest PEM read (one certificate).
pub const MAX_KEPT: usize = 500;
const MAX_PEM: usize = 16 * 1024;

/// A GTlsCertificate of ours (a reference, let go of when dropped).
pub struct Cert(GPointer);

impl Drop for Cert {
    fn drop(&mut self) {
        // SAFETY: the reference this holds, let go of once.
        unsafe { (lib().g_object_unref)(self.0) }
    }
}

/// A certificate's words for the warning page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    pub subject: String,
    pub issuer: String,
    /// When it runs out (seconds since 1970; 0: not known).
    pub not_after: u64,
    /// SHA-256 of its DER, as hex pairs with colons.
    pub fingerprint: String,
}

/// A string GLib hands us (ours to free), as text.
unsafe fn owned(p: *mut std::os::raw::c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: a NUL-terminated string GLib made, freed after reading.
    unsafe {
        let s = CStr::from_ptr(p).to_string_lossy().into_owned();
        (lib().g_free)(p as GPointer);
        s
    }
}

impl Cert {
    /// A new reference to `p` (a live GTlsCertificate).
    ///
    /// # Safety
    /// `p` is a live GTlsCertificate.
    pub(crate) unsafe fn hold(p: GPointer) -> Cert {
        // SAFETY: the caller's live certificate.
        unsafe { (lib().g_object_ref)(p) };
        Cert(p)
    }

    /// Made again from its PEM.
    pub fn from_pem(pem: &str) -> Option<Cert> {
        let c = CString::new(pem).ok()?;
        let mut error = std::ptr::null_mut();
        // SAFETY: a C string; GLib copies it; the error is freed if set.
        let p = unsafe { (lib().g_tls_certificate_new_from_pem)(c.as_ptr(), -1, &mut error) };
        if !error.is_null() {
            // The error GLib set, freed (why it failed is not shown).
            let _ = lib().take_error(error);
        }
        (!p.is_null()).then_some(Cert(p))
    }

    /// Its PEM text.
    pub fn pem(&self) -> String {
        let mut p: *mut std::os::raw::c_char = std::ptr::null_mut();
        // SAFETY: our certificate; "certificate-pem" is a string property,
        // copied into `p` (ours to free); the list ends with NULL.
        unsafe {
            let out: *mut *mut std::os::raw::c_char = &mut p;
            (lib().g_object_get)(self.0, c"certificate-pem".as_ptr(), out, std::ptr::null::<u8>());
            owned(p)
        }
    }

    /// Whether `other` is the same certificate.
    pub fn same(&self, other: &Cert) -> bool {
        // SAFETY: two live certificates.
        unsafe { (lib().g_tls_certificate_is_same)(self.0, other.0) != 0 }
    }

    pub fn info(&self) -> Info {
        let lib = lib();
        let o = &lib.optional;
        // SAFETY: our certificate; each string ours to free, the date ours to unref.
        let (subject, issuer, not_after) = unsafe {
            let subject = o.g_tls_certificate_get_subject_name.map(|f| owned(f(self.0))).unwrap_or_default();
            let issuer = o.g_tls_certificate_get_issuer_name.map(|f| owned(f(self.0))).unwrap_or_default();
            let not_after = match (o.g_tls_certificate_get_not_valid_after, o.g_date_time_to_unix, o.g_date_time_unref)
            {
                (Some(get), Some(unix), Some(unref)) => {
                    let d = get(self.0);
                    if d.is_null() {
                        0
                    } else {
                        let t = unix(d).max(0) as u64;
                        unref(d);
                        t
                    }
                }
                _ => 0,
            };
            (subject, issuer, not_after)
        };
        Info { subject, issuer, not_after, fingerprint: fingerprint(&self.pem()) }
    }

    /// Allowed for `host` in the default network session from now on.
    pub fn allow(&self, host: &str) {
        let Ok(h) = CString::new(host) else { return };
        let lib = lib();
        // SAFETY: the default session lives as long as the process; our
        // certificate (WebKit keeps its own reference); a C string.
        unsafe {
            let session = (lib.webkit_network_session_get_default)();
            if !session.is_null() {
                (lib.webkit_network_session_allow_tls_certificate_for_host)(session, self.0, h.as_ptr());
            }
        }
    }
}

/// SHA-256 of the DER in `pem`, as "AB:CD:…" (empty if it cannot be read).
pub fn fingerprint(pem: &str) -> String {
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    let Ok(b64) = CString::new(body) else { return String::new() };
    let lib = lib();
    // SAFETY: a C string; the decoded bytes and the checksum are ours to free.
    let hex = unsafe {
        let mut len = 0usize;
        let der = (lib.g_base64_decode)(b64.as_ptr(), &mut len);
        if der.is_null() {
            return String::new();
        }
        let sum = owned((lib.g_compute_checksum_for_data)(2, der, len));
        (lib.g_free)(der as GPointer);
        sum
    };
    colons(&hex)
}

/// Hex digits as upper-case pairs with colons between them.
fn colons(hex: &str) -> String {
    let up = hex.to_ascii_uppercase();
    let pairs: Vec<&str> = (0..up.len() / 2).map(|i| &up[2 * i..2 * i + 2]).collect();
    pairs.join(":")
}

/// One accepted certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub host: String,
    pub fingerprint: String,
    pub not_after: u64,
    pub pem: String,
}

/// Every accepted certificate, one a host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Accepteds {
    pub list: Vec<Accepted>,
}

/// A host as kept: one word, lower case, no port.
fn clean_host(host: &str) -> Option<String> {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    (!h.is_empty() && h.len() <= 253 && h.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:[]".contains(&b)))
        .then_some(h)
}

impl Accepteds {
    /// `host`'s certificate accepted (one a host: a new one replaces the old).
    pub fn accept(&mut self, host: &str, cert: &Cert) -> bool {
        let Some(host) = clean_host(host) else { return false };
        let pem = cert.pem();
        if pem.is_empty() || pem.len() > MAX_PEM {
            return false;
        }
        let info = cert.info();
        self.list.retain(|a| a.host != host);
        if self.list.len() >= MAX_KEPT {
            return false;
        }
        self.list.push(Accepted { host, fingerprint: info.fingerprint, not_after: info.not_after, pem });
        true
    }

    /// `host`'s taken back; true if there was one.
    pub fn forget(&mut self, host: &str) -> bool {
        let n = self.list.len();
        self.list.retain(|a| a.host != host);
        self.list.len() != n
    }

    /// Those of `site` and the hosts under it taken back (its data forgotten).
    pub fn forget_site(&mut self, site: &str) -> bool {
        let n = self.list.len();
        self.list.retain(|a| !crate::protection::under(&a.host, site));
        self.list.len() != n
    }

    /// Each allowed for its host (the service starting).
    pub fn allow_all(&self) {
        for a in &self.list {
            if let Some(c) = Cert::from_pem(&a.pem) {
                c.allow(&a.host);
            }
        }
    }

    /// As the file keeps them: "vergence-certificates 1", then for each a
    /// line "host <host> <fingerprint> <not after>" and its PEM.
    pub fn text(&self) -> String {
        let mut out = String::from("vergence-certificates 1\n");
        for a in &self.list {
            out.push_str(&format!("host {} {} {}\n", a.host, a.fingerprint, a.not_after));
            out.push_str(a.pem.trim_end());
            out.push('\n');
        }
        out
    }

    /// Read from the file's text; what makes no sense is skipped.
    pub fn parse(text: &str) -> Accepteds {
        let mut list: Vec<Accepted> = Vec::new();
        let mut cur: Option<Accepted> = None;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("host ") {
                let mut f = rest.split_whitespace();
                cur = match (f.next().and_then(clean_host), f.next(), f.next().and_then(|t| t.parse().ok())) {
                    (Some(host), Some(fp), Some(not_after)) => {
                        Some(Accepted { host, fingerprint: fp.to_string(), not_after, pem: String::new() })
                    }
                    _ => None,
                };
            } else if let Some(a) = cur.as_mut()
                && a.pem.len() + line.len() < MAX_PEM
            {
                a.pem.push_str(line);
                a.pem.push('\n');
                if line.starts_with("-----END CERTIFICATE-----") {
                    let a = cur.take().expect("current");
                    if list.len() < MAX_KEPT && !list.iter().any(|b| b.host == a.host) {
                        list.push(a);
                    }
                }
            }
        }
        Accepteds { list }
    }

    pub fn load(path: &Path) -> Accepteds {
        std::fs::read_to_string(path).map(|t| Accepteds::parse(&t)).unwrap_or_default()
    }

    /// Written owner-only, whole or not at all.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::protection::write_whole(path, self.text().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEM: &str = "-----BEGIN CERTIFICATE-----\nMIIBszCCAVmgAwIBAgIU\nAbCd==\n-----END CERTIFICATE-----\n";

    #[test]
    fn kept_as_text_and_read_back() {
        let a = Accepteds {
            list: vec![
                Accepted {
                    host: "10.44.0.6".into(),
                    fingerprint: "AB:CD".into(),
                    not_after: 1_900_000_000,
                    pem: PEM.into(),
                },
                Accepted {
                    host: "router.home.arpa".into(),
                    fingerprint: "EF:01".into(),
                    not_after: 0,
                    pem: PEM.into(),
                },
            ],
        };
        assert_eq!(Accepteds::parse(&a.text()), a);
    }

    #[test]
    fn a_broken_file_read_as_far_as_it_makes_sense() {
        let text = format!(
            "vergence-certificates 1\nhost bad host here\n{PEM}host a.example AA 0\n{PEM}host a.example BB 0\n{PEM}\
             host b.example CC x\n{PEM}host c.example DD 5\n-----BEGIN CERTIFICATE-----\nno end\n"
        );
        let a = Accepteds::parse(&text);
        assert_eq!(a.list.len(), 1, "one a host, a bad line skipped, an unfinished PEM left out");
        assert_eq!(a.list[0].fingerprint, "AA");
    }

    #[test]
    fn hosts_kept_one_word_lower_case() {
        assert_eq!(clean_host("Router.Home.Arpa."), Some("router.home.arpa".into()));
        assert_eq!(clean_host("[fe80::1]"), Some("[fe80::1]".into()));
        assert_eq!(clean_host("a b"), None);
        assert_eq!(clean_host(""), None);
    }

    #[test]
    fn forgotten_by_host_and_by_site() {
        let mut a = Accepteds::default();
        for h in ["router.home.arpa", "calendar.home.arpa", "10.44.0.6"] {
            a.list.push(Accepted { host: h.into(), fingerprint: String::new(), not_after: 0, pem: PEM.into() });
        }
        assert!(a.forget("10.44.0.6"));
        assert!(!a.forget("10.44.0.6"));
        assert!(a.forget_site("home.arpa"));
        assert!(a.list.is_empty());
    }

    #[test]
    fn fingerprints_in_pairs() {
        assert_eq!(colons("ab12ef"), "AB:12:EF");
    }
}
