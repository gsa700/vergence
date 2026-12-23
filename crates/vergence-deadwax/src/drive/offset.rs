//! A drive's read offset, in samples, from the list Deadwax keeps.
//!
//! The file is a JSON object. The key is the vendor, model and revision with
//! the spacing collapsed, because the kernel and an INQUIRY pad the model
//! differently and an offset belongs to the model and the firmware.

use std::path::Path;

use crate::json::{Json, JsonRead};

/// Vendor, model and revision as one key: the words, single-spaced.
pub fn offset_key(vendor: &str, model: &str, revision: &str) -> String {
    format!("{vendor} {model} {revision}").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The offset on file for this drive, in samples. None when the file is
/// missing, is not an object, or has no entry for this model and firmware.
pub fn read_offset(vendor: &str, model: &str, revision: &str, path: &Path) -> Option<i32> {
    let text = std::fs::read_to_string(path).ok()?;
    let value = crate::json::parse(&text).ok()?;
    let Json::Object(entries) = value else { return None };
    let want = offset_key(vendor, model, revision);
    entries.into_iter().find(|(name, _)| offset_key(name, "", "") == want).and_then(|(_, n)| n.as_i32())
}

#[cfg(test)]
mod tests {
    use super::{offset_key, read_offset};

    #[test]
    fn spacing_in_the_model_does_not_change_the_key() {
        assert_eq!(offset_key("PIONEER ", "BD-RW   BDR-209D", "1.10"), offset_key("PIONEER", "BD-RW BDR-209D", "1.10"));
    }

    #[test]
    fn an_offset_is_read_back_for_the_same_firmware() {
        let path = std::env::temp_dir().join(format!("deadwax-offsets-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, "{\"PIONEER BD-RW   BDR-209D 1.10\": 667, \"ASUS DRW-24D5MT 1.00\": 6}\n").unwrap();
        assert_eq!(read_offset("PIONEER", "BD-RW BDR-209D", "1.10", &path), Some(667));
        assert_eq!(read_offset("ASUS", "DRW-24D5MT", "1.00", &path), Some(6));
        assert_eq!(read_offset("PIONEER", "BD-RW BDR-209D", "1.00", &path), None);
        assert_eq!(
            read_offset("PIONEER", "BD-RW BDR-209D", "1.10", std::path::Path::new("/no/such/drives.json")),
            None
        );
        let _ = std::fs::remove_file(&path);
    }
}
