//! The fields a person edits, and what each is called inside a file: the
//! Avalonia Marginal's FieldMap.cs. The names follow MusicBrainz Picard's
//! mapping, so what Marginal writes reads the same in Picard, Navidrome,
//! AlbumWall and most players (spec §4).
//!
//! Freeform MP4 keys are iTunes "----" atoms: "----:com.apple.iTunes:<NAME>".

/// A field, with its key in each format. `id3v23` is set only where ID3v2.3
/// differs from v2.4 (the dates).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Field {
    pub name: &'static str,
    pub flac: &'static str,
    pub id3v2: &'static str,
    pub mp4: &'static str,
    pub id3v23: Option<&'static str>,
}

const fn field(name: &'static str, flac: &'static str, id3v2: &'static str, mp4: &'static str) -> Field {
    Field { name, flac, id3v2, mp4, id3v23: None }
}

pub const TITLE: Field = field("Title", "TITLE", "TIT2", "©nam");
pub const ARTIST: Field = field("Artist", "ARTIST", "TPE1", "©ART");
pub const ALBUM: Field = field("Album", "ALBUM", "TALB", "©alb");
pub const ALBUM_ARTIST: Field = field("Album artist", "ALBUMARTIST", "TPE2", "aART");
pub const TRACK: Field = field("Track", "TRACKNUMBER", "TRCK", "trkn");
pub const DISC: Field = field("Disc", "DISCNUMBER", "TPOS", "disk");
pub const DATE: Field = Field { id3v23: Some("TYER"), ..field("Date", "DATE", "TDRC", "©day") };
pub const ORIGINAL_DATE: Field = Field {
    id3v23: Some("TORY"),
    ..field("Original date", "ORIGINALDATE", "TDOR", "----:com.apple.iTunes:ORIGINALDATE")
};
pub const GENRE: Field = field("Genre", "GENRE", "TCON", "©gen");
pub const LABEL: Field = field("Label", "LABEL", "TPUB", "----:com.apple.iTunes:LABEL");
pub const CATALOG_NUMBER: Field =
    field("Catalog no.", "CATALOGNUMBER", "TXXX:CATALOGNUMBER", "----:com.apple.iTunes:CATALOGNUMBER");
pub const BARCODE: Field = field("Barcode", "BARCODE", "TXXX:BARCODE", "----:com.apple.iTunes:BARCODE");
pub const MUSICBRAINZ_RELEASE: Field = field(
    "MusicBrainz release",
    "MUSICBRAINZ_ALBUMID",
    "TXXX:MusicBrainz Album Id",
    "----:com.apple.iTunes:MusicBrainz Album Id",
);
pub const MUSICBRAINZ_RELEASE_GROUP: Field = field(
    "MusicBrainz release group",
    "MUSICBRAINZ_RELEASEGROUPID",
    "TXXX:MusicBrainz Release Group Id",
    "----:com.apple.iTunes:MusicBrainz Release Group Id",
);
pub const LYRICS: Field = field("Lyrics", "LYRICS", "USLT", "©lyr");
/// "1" on every track of a compilation (Picard's mapping).
pub const COMPILATION: Field = field("Compilation", "COMPILATION", "TCMP", "cpil");

pub const ALL: [Field; 16] = [
    TITLE,
    ARTIST,
    ALBUM,
    ALBUM_ARTIST,
    TRACK,
    DISC,
    DATE,
    ORIGINAL_DATE,
    GENRE,
    LABEL,
    CATALOG_NUMBER,
    BARCODE,
    MUSICBRAINZ_RELEASE,
    MUSICBRAINZ_RELEASE_GROUP,
    LYRICS,
    COMPILATION,
];

/// The Album fields table, in its order: what describes the album. Title,
/// Track and Lyrics are each track's own and live in the track table.
pub const ALBUM_TABLE: [Field; 13] = [
    ALBUM,
    ALBUM_ARTIST,
    ARTIST,
    DATE,
    ORIGINAL_DATE,
    DISC,
    COMPILATION,
    GENRE,
    LABEL,
    CATALOG_NUMBER,
    BARCODE,
    MUSICBRAINZ_RELEASE,
    MUSICBRAINZ_RELEASE_GROUP,
];

/// May rightly differ from track to track: a guest on one song.
pub fn varies_by_track(f: Field) -> bool {
    f == ARTIST
}

/// "6/9" as its number and total; either may be missing. Blank is neither.
pub fn split_pair(value: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(v) = value.filter(|v| !v.trim().is_empty()) else { return (None, None) };
    let mut parts = v.splitn(2, '/').map(str::trim);
    let n = parts.next().filter(|s| !s.is_empty()).map(str::to_string);
    let total = parts.next().filter(|s| !s.is_empty()).map(str::to_string);
    (n, total)
}

/// Lyrics as kept: line ends as "\n", each line's trailing spaces gone, the
/// whole trimmed (Spindle's Lrc.Tidy). A format may give its line ends back
/// its own way, so lyrics are compared like this.
pub fn tidy_lyrics(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.split('\n').map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_split_as_marginal_splits_them() {
        assert_eq!(split_pair(Some("6/9")), (Some("6".into()), Some("9".into())));
        assert_eq!(split_pair(Some(" 6 / 9 ")), (Some("6".into()), Some("9".into())));
        assert_eq!(split_pair(Some("6")), (Some("6".into()), None));
        assert_eq!(split_pair(Some("/9")), (None, Some("9".into())));
        assert_eq!(split_pair(Some("  ")), (None, None));
        assert_eq!(split_pair(None), (None, None));
    }

    #[test]
    fn lyrics_are_compared_tidied() {
        assert_eq!(tidy_lyrics("a  \r\nb\rc\n\n"), "a\nb\nc");
    }
}
