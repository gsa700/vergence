//! A disc's table of contents, in the one form every id formula reads.
//!
//! Positions are LSNs: sectors from the start of the program area, so track 1
//! of most discs starts at 0. The 150-sector lead-in is not stored here. Each
//! formula adds it itself, so "where the track is" stays one number.

/// One track. `start_lsn` is the first sector of the track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TocTrack {
    pub number: i32,
    pub start_lsn: i32,
    pub is_audio: bool,
}

/// Tracks in order, and the sector where the lead-out starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toc {
    tracks: Vec<TocTrack>,
    leadout_lsn: i32,
}

impl Toc {
    /// Sectors between the end of one session and the start of the next. On an
    /// enhanced CD the audio ends this far before the data track, and every
    /// disc-id scheme uses that point, not the disc lead-out.
    pub const SESSION_GAP: i32 = 11400;
    pub const SECTORS_PER_SECOND: i32 = 75;
    pub const LEAD_IN: i32 = 150;
    /// Where a CD's own clock ends, at 99 minutes, 59 seconds and 74 frames.
    /// The memory for a rip is asked for by what the drive says of the disc.
    pub const LONGEST: i32 = 100 * 60 * Self::SECTORS_PER_SECOND - Self::LEAD_IN;

    /// Rejects an empty list, a gap in the track numbers, a track that does not
    /// start after the one before it, or a lead-out that does not follow the
    /// last track, or a disc longer than a CD can be. A bad TOC must not produce an id.
    pub fn new(tracks: Vec<TocTrack>, leadout_lsn: i32) -> Result<Self, &'static str> {
        if tracks.is_empty() {
            return Err("a TOC needs at least one track");
        }
        for pair in tracks.windows(2) {
            if pair[1].number != pair[0].number + 1 {
                return Err("track numbers are not consecutive");
            }
            if pair[1].start_lsn <= pair[0].start_lsn {
                return Err("a track does not start after the one before it");
            }
        }
        if leadout_lsn <= tracks[tracks.len() - 1].start_lsn {
            return Err("the lead-out must come after the last track");
        }
        if leadout_lsn > Self::LONGEST {
            return Err("the disc is longer than a CD can be");
        }
        Ok(Self { tracks, leadout_lsn })
    }

    pub fn tracks(&self) -> &[TocTrack] {
        &self.tracks
    }

    pub fn leadout_lsn(&self) -> i32 {
        self.leadout_lsn
    }

    pub fn first_track(&self) -> i32 {
        self.tracks[0].number
    }

    pub fn last_track(&self) -> i32 {
        self.tracks[self.tracks.len() - 1].number
    }

    /// Tracks a disc id describes. Data tracks at the end (an enhanced CD's
    /// data session) are left out. A data track anywhere else stays, because
    /// MusicBrainz and AccurateRip both count it there.
    pub fn id_tracks(&self) -> Vec<TocTrack> {
        let mut end = self.tracks.len();
        while end > 1 && !self.tracks[end - 1].is_audio {
            end -= 1;
        }
        self.tracks[..end].to_vec()
    }

    /// Where the audio ends, as disc ids see it: the lead-out, or on an
    /// enhanced CD the start of the data session less the gap between sessions.
    pub fn audio_leadout_lsn(&self) -> i32 {
        let ids = self.id_tracks();
        if ids.len() == self.tracks.len() {
            self.leadout_lsn
        } else {
            self.tracks[ids.len()].start_lsn - Self::SESSION_GAP
        }
    }

    pub fn track(&self, number: i32) -> Option<&TocTrack> {
        let i = number - self.first_track();
        if i < 0 {
            return None;
        }
        self.tracks.get(i as usize)
    }

    /// First sector after this track: the next track's start, or the lead-out.
    /// The length of a track is this minus its start. On an enhanced CD the
    /// last audio track is shorter than that for a disc id; that adjustment
    /// belongs to the id, not here.
    pub fn end_lsn(&self, number: i32) -> Option<i32> {
        let i = number.checked_sub(self.first_track())?;
        let i = usize::try_from(i).ok()?;
        if i >= self.tracks.len() {
            return None;
        }
        Some(if i + 1 < self.tracks.len() { self.tracks[i + 1].start_lsn } else { self.leadout_lsn })
    }
}
