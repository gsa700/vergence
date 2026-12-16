//! A library on disk: the folders under a root that hold music, and each
//! read as an album. The Avalonia Marginal's Library and AlbumReader.Read.
//!
//! With write, the only module that opens files. Folders are listed first
//! and albums read one at a time after, so the window can show the albums
//! as they come. Folder links are not followed (a link back up would never
//! end), hidden folders are skipped, and a folder that cannot be listed is
//! passed over: an album of no tracks, never an error. Tags are read here
//! from the tag area only (read.rs); a track's length comes from Hymie's
//! confined helper, as AlbumWall reads it.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::album::{Album, FolderImage, TrackFile};
use crate::format::Format;
use crate::read;

/// Deeper than any library is arranged: a guard, not a limit anyone meets.
const MAX_DEPTH: usize = 32;

/// A music file Marginal reads: FLAC, MP3 or M4A, not a macOS AppleDouble
/// ("._01 Track.mp3") and not Write's own working copy.
pub fn is_music(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    Format::of(path).is_some() && !name.starts_with("._") && !name.starts_with(crate::write::TEMP_PREFIX)
}

/// Every folder under `root` (and `root` itself) that holds music files, in
/// path order. `stop` is asked between folders: a new library opened while
/// this one is listed ends the walk.
pub fn album_folders(root: &Path, stop: &dyn Fn() -> bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut work = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = work.pop() {
        if stop() {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut subs = Vec::new();
        let mut music = false;
        for e in entries.flatten() {
            let name = e.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            // file_type does not follow links: a linked folder is no folder here.
            match e.file_type() {
                Ok(t) if t.is_dir() => subs.push(e.path()),
                Ok(t) if t.is_file() => music |= is_music(&e.path()),
                _ => {}
            }
        }
        if music {
            out.push(dir);
        }
        if depth < MAX_DEPTH {
            subs.sort_by_key(|s| std::cmp::Reverse(s.to_string_lossy().to_lowercase()));
            work.extend(subs.into_iter().map(|s| (s, depth + 1)));
        }
    }
    out
}

/// What reads a track's length. Hymie's helper in the app; tests leave it out.
pub trait Lengths {
    /// Seconds and kilobits per second, or None.
    fn length(&mut self, path: &Path) -> Option<(f64, u32)>;
}

impl Lengths for vergence_hymie::helper::Scanner {
    fn length(&mut self, path: &Path) -> Option<(f64, u32)> {
        let f = self.facts(path).ok()?;
        let seconds = f.seconds();
        let bytes = std::fs::metadata(path).ok()?.len();
        let kbps = if seconds > 0.0 { (bytes as f64 * 8.0 / seconds / 1000.0).round() as u32 } else { 0 };
        Some((seconds, kbps))
    }
}

/// No lengths: every track 0 s.
pub struct NoLengths;

impl Lengths for NoLengths {
    fn length(&mut self, _: &Path) -> Option<(f64, u32)> {
        None
    }
}

/// The album in `folder`, read and judged.
pub fn read_album(folder: &Path, lengths: &mut dyn Lengths) -> Album {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .map(|r| {
            r.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| e.path())
                .filter(|p| is_music(p))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let tracks = files.into_iter().map(|p| read_track(&p, lengths)).collect();
    let cover = image(folder, "cover.jpg").or_else(|| image(folder, "folder.jpg"));
    let back = image(folder, "back.jpg");
    Album::new(folder.to_path_buf(), tracks, cover, back)
}

/// One file, read.
pub fn read_track(path: &Path, lengths: &mut dyn Lengths) -> TrackFile {
    let read = match (Format::of(path), plain_file(path)) {
        (Some(format), Some(f)) => {
            let mut src = FileSource::new(f);
            read::read(format, &mut src)
        }
        (None, _) => Err("not a FLAC, MP3 or M4A file".into()),
        (_, None) => Err("not a plain file, or cannot be opened".into()),
    };
    let (seconds, kbps) = if read.is_ok() { lengths.length(path).unwrap_or((0.0, 0)) } else { (0.0, 0) };
    let lrc = path.with_extension("lrc").is_file();
    TrackFile { path: path.to_path_buf(), seconds, kbps, read, lrc }
}

/// The front cover's bytes inside a music file, if it has one.
pub fn front_cover(path: &Path) -> Option<Vec<u8>> {
    let format = Format::of(path)?;
    let mut src = FileSource::new(plain_file(path)?);
    read::front_cover(format, &mut src).ok().flatten()
}

/// A picture file beside the tracks, read whole if it is a plain file of a
/// sensible size (64 MB at most).
pub fn picture_file(path: &Path) -> Option<Vec<u8>> {
    let mut f = plain_file(path)?;
    let mut b = Vec::new();
    (&mut f).take((64 << 20) + 1).read_to_end(&mut b).ok()?;
    (b.len() <= 64 << 20).then_some(b)
}

/// The .lrc beside a track, if it is a plain file of at most 1 MB (a link to
/// /dev/zero or a pipe in its place froze the Avalonia Marginal).
pub fn lrc_text(track: &Path) -> Option<String> {
    let mut f = plain_file(&crate::lyrics::lrc_path(track))?;
    let mut b = Vec::new();
    (&mut f).take((1 << 20) + 1).read_to_end(&mut b).ok()?;
    (b.len() <= 1 << 20).then(|| String::from_utf8_lossy(&b).into_owned())
}

/// The file opened for reading if it is a plain file (never a link, a pipe
/// or a device: a FIFO named cover.jpg would hang the read).
fn plain_file(path: &Path) -> Option<File> {
    let m = std::fs::symlink_metadata(path).ok()?;
    if !m.is_file() {
        return None;
    }
    File::open(path).ok()
}

/// A picture beside the tracks, measured from its first bytes (a JPEG's
/// frame header can sit behind an EXIF thumbnail: plenty is read).
fn image(folder: &Path, name: &str) -> Option<FolderImage> {
    let path = folder.join(name);
    std::fs::symlink_metadata(&path).ok()?;
    let unknown = FolderImage { name: name.into(), size: None, bytes: 0 };
    let Some(mut f) = plain_file(&path) else { return Some(unknown) };
    let bytes = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut head = Vec::new();
    if (&mut f).take(256 << 10).read_to_end(&mut head).is_err() {
        return Some(unknown);
    }
    let size = crate::change::image_size(&head).map(|(w, h, _)| (w, h));
    Some(FolderImage { name: name.into(), size, bytes })
}

/// A file read at offsets, for read.rs.
struct FileSource {
    file: File,
    size: u64,
}

impl FileSource {
    fn new(file: File) -> FileSource {
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        FileSource { file, size }
    }
}

impl read::Source for FileSource {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, at: u64, len: usize) -> Result<Vec<u8>, String> {
        let len = len.min(self.size.saturating_sub(at) as usize);
        let mut buf = vec![0; len];
        self.file.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
        self.file.read_exact(&mut buf).map_err(|e| e.to_string())?;
        Ok(buf)
    }
}
