//! How a rip is laid out: folder style, track style, and which files to write
//! beside the audio.
//!
//! The defaults are the library's convention, `Artist/YEAR - Album` and
//! `Artist - NN - Title.flac`. This is a record of those choices. Nothing here
//! reads a settings file or keeps a process-wide value.

/// Where an album sits in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderStyle {
    /// `Artist/1989 - Album`.
    ArtistYearAlbum,
    /// `Artist/Album (1989)`.
    ArtistAlbumYear,
    /// `Artist/Album`.
    ArtistAlbum,
    /// `Artist - Album`, one level under the library.
    ArtistDashAlbum,
}

/// How one track's file is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackStyle {
    /// `Artist - 01 - Title.flac`.
    ArtistNumberTitle,
    /// `01 - Title.flac`.
    NumberDashTitle,
    /// `01 Title.flac`.
    NumberTitle,
}

/// The choices a rip uses. They apply to new rips; nothing here renames a
/// file that is already in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filing {
    pub folder: FolderStyle,
    pub track: TrackStyle,
    pub embed_cover: bool,
    pub back_cover: bool,
    pub cue: bool,
    pub m3u: bool,
    pub replay_gain: bool,
    /// Words fetched after a rip. Off unless a rip asks for them.
    pub lyrics: bool,
    /// Words without times, when no synced lyric was found.
    pub plain_lyrics: bool,
}

impl Default for Filing {
    fn default() -> Self {
        Self {
            folder: FolderStyle::ArtistYearAlbum,
            track: TrackStyle::ArtistNumberTitle,
            embed_cover: false,
            back_cover: true,
            cue: true,
            m3u: true,
            replay_gain: true,
            lyrics: false,
            plain_lyrics: true,
        }
    }
}
