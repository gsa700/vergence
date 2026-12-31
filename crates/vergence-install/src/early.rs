//! The keyboard layout for the start-up image. The one that is copied was
//! made with the live image and fits any computer, so only this is missing in
//! it: a small archive put after it, which the kernel unpacks over the first.

/// A file for the end of a start-up image: a cpio archive ("newc") of one
/// file and its folder. `path` has no slash in front.
pub fn archive(folder: &str, path: &str, contents: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut number = 1;
    let mut entry = |name: &str, mode: u32, data: &[u8]| {
        out.extend_from_slice(b"070701");
        // ino, mode, uid, gid, nlink, mtime, filesize, devmajor, devminor,
        // rdevmajor, rdevminor, namesize, check.
        let links = if mode & 0o170000 == 0o040000 { 2 } else { 1 };
        let n = [number, mode, 0, 0, links, 0, data.len() as u32, 0, 0, 0, 0, name.len() as u32 + 1, 0];
        number += 1;
        for v in n {
            out.extend_from_slice(format!("{v:08X}").as_bytes());
        }
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    };
    entry(folder, 0o040755, b"");
    entry(path, 0o100644, contents);
    entry("TRAILER!!!", 0, b"");
    while out.len() % 512 != 0 {
        out.push(0);
    }
    out
}

/// How many zero bytes go between: an archive begins at a multiple of four.
pub fn gap(len: u64) -> usize {
    ((4 - len % 4) % 4) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_of_one_file() {
        let a = archive("etc", "etc/vconsole.conf", b"KEYMAP=\"de-latin1\"\n");
        assert_eq!(a.len() % 512, 0);
        assert!(a.starts_with(b"070701"));
        // The second entry begins where the first one's name ends, evenly.
        let second = (110 + "etc".len() + 1).next_multiple_of(4);
        assert_eq!(&a[second..second + 6], b"070701");
        assert_eq!(&a[second + 54..second + 62], b"00000013");
        let name = second + 110;
        assert_eq!(&a[name..name + 18], b"etc/vconsole.conf\0");
        let data = (name + 18).next_multiple_of(4);
        assert_eq!(&a[data..data + 19], b"KEYMAP=\"de-latin1\"\n");
        assert_eq!([0, 1, 2, 3, 4].map(gap), [0, 3, 2, 1, 0]);
    }
}
