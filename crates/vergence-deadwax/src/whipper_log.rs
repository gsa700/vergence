//! A whipper 0.10.0 rip log, read for the numbers a port is checked against.
//!
//! The log looks like YAML but is not reliably YAML (values are quoted only
//! when they have to be), so it is read line by line for the few keys that
//! matter. The same reader checks a log this crate writes.

use crate::toc::{Toc, TocTrack};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArResult {
    pub result: Option<String>,
    pub confidence: Option<i32>,
    pub local_crc: Option<u32>,
    pub remote_crc: Option<u32>,
}

impl ArResult {
    fn empty() -> Self {
        Self { result: None, confidence: None, local_crc: None, remote_crc: None }
    }

    pub fn is_match(&self) -> bool {
        self.result.as_deref().is_some_and(|r| r.starts_with("Found, exact match"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogTrack {
    pub number: i32,
    pub test_crc: Option<u32>,
    pub copy_crc: Option<u32>,
    pub v1: Option<ArResult>,
    pub v2: Option<ArResult>,
    pub status: Option<String>,
}

/// TOC entries as whipper listed them: number, first sector, last sector.
/// Entry 0, when present, is the stretch before track 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TocEntry {
    pub number: i32,
    pub start: i32,
    pub end: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WhipperLog {
    pub drive: Option<String>,
    pub read_offset: Option<i32>,
    pub cddb_id: Option<u32>,
    pub musicbrainz_id: Option<String>,
    pub musicbrainz_lookup_url: Option<String>,
    toc: Vec<TocEntry>,
    tracks: Vec<LogTrack>,
}

impl WhipperLog {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut log = Self {
            drive: None,
            read_offset: None,
            cddb_id: None,
            musicbrainz_id: None,
            musicbrainz_lookup_url: None,
            toc: Vec::new(),
            tracks: Vec::new(),
        };
        log.walk(text);
        Ok(log)
    }

    /// whipper lists audio before track 1 as a track 0 entry, even when it is
    /// under half a second and never ripped to a file.
    pub fn has_pre_track_gap(&self) -> bool {
        self.toc.first().is_some_and(|e| e.number == 0)
    }

    pub fn toc_entries(&self) -> &[TocEntry] {
        &self.toc
    }

    pub fn tracks(&self) -> &[LogTrack] {
        &self.tracks
    }

    /// The MusicBrainz TOC string from the lookup URL: whipper's own statement
    /// of the TOC, in the form [`crate::disc_id::musicbrainz_toc`] produces.
    pub fn musicbrainz_toc(&self) -> Option<String> {
        let url = self.musicbrainz_lookup_url.as_deref()?;
        let q = url.find('?')?;
        for pair in url[q + 1..].split('&') {
            if let Some(value) = pair.strip_prefix("toc=") {
                return Some(value.to_string());
            }
        }
        None
    }

    /// The disc's TOC rebuilt from the log. whipper logs do not say which
    /// tracks are data, so every track is taken as audio.
    pub fn to_toc(&self) -> Result<Toc, String> {
        let entries: Vec<_> = self.toc.iter().copied().filter(|e| e.number > 0).collect();
        if entries.is_empty() {
            return Err("whipper log has no TOC".to_string());
        }
        let last = entries[entries.len() - 1];
        let tracks =
            entries.iter().map(|e| TocTrack { number: e.number, start_lsn: e.start, is_audio: true }).collect();
        Toc::new(tracks, last.end + 1).map_err(|e| e.to_string())
    }

    fn walk(&mut self, text: &str) {
        #[derive(Clone, Copy, PartialEq)]
        enum Section {
            None,
            Toc,
            Tracks,
        }
        let mut section = Section::None;
        let mut number: Option<i32> = None;
        let mut start: Option<i32> = None;
        let mut end: Option<i32> = None;
        let mut test: Option<u32> = None;
        let mut copy: Option<u32> = None;
        let mut status: Option<String> = None;
        let mut v1: Option<ArResult> = None;
        let mut v2: Option<ArResult> = None;
        let mut ar_version = 0i32;

        let flush_toc =
            |toc: &mut Vec<TocEntry>, number: &Option<i32>, start: &mut Option<i32>, end: &mut Option<i32>| {
                if let (Some(n), Some(s), Some(e)) = (*number, *start, *end) {
                    toc.push(TocEntry { number: n, start: s, end: e });
                }
                *start = None;
                *end = None;
            };
        let flush_track = |tracks: &mut Vec<LogTrack>,
                           number: &Option<i32>,
                           test: &mut Option<u32>,
                           copy: &mut Option<u32>,
                           status: &mut Option<String>,
                           v1: &mut Option<ArResult>,
                           v2: &mut Option<ArResult>,
                           ar_version: &mut i32| {
            if let Some(n) = *number {
                tracks.push(LogTrack {
                    number: n,
                    test_crc: *test,
                    copy_crc: *copy,
                    v1: v1.clone(),
                    v2: v2.clone(),
                    status: status.clone(),
                });
            }
            *test = None;
            *copy = None;
            *status = None;
            *v1 = None;
            *v2 = None;
            *ar_version = 0;
        };

        for raw in text.lines() {
            let line = raw.trim_end_matches(['\r', ' ']);
            let trimmed = line.trim_start();
            let indent = line.len() - trimmed.len();

            if indent == 0 && !trimmed.is_empty() {
                if section == Section::Toc {
                    flush_toc(&mut self.toc, &number, &mut start, &mut end);
                }
                if section == Section::Tracks {
                    flush_track(
                        &mut self.tracks,
                        &number,
                        &mut test,
                        &mut copy,
                        &mut status,
                        &mut v1,
                        &mut v2,
                        &mut ar_version,
                    );
                }
                number = None;
                section = match trimmed {
                    "TOC:" => Section::Toc,
                    "Tracks:" => Section::Tracks,
                    _ => Section::None,
                };
                continue;
            }

            if section != Section::None
                && indent == 2
                && let Some(body) = trimmed.strip_suffix(':')
                && let Ok(entry) = body.parse::<i32>()
            {
                if section == Section::Toc {
                    flush_toc(&mut self.toc, &number, &mut start, &mut end);
                } else {
                    flush_track(
                        &mut self.tracks,
                        &number,
                        &mut test,
                        &mut copy,
                        &mut status,
                        &mut v1,
                        &mut v2,
                        &mut ar_version,
                    );
                }
                number = Some(entry);
                continue;
            }

            let Some(colon) = trimmed.find(':') else { continue };
            if colon == 0 {
                continue;
            }
            let key = &trimmed[..colon];
            let value = unquote(trimmed[colon + 1..].trim());

            match section {
                Section::None => match key {
                    "Drive" => self.drive = Some(value),
                    "Read offset correction" => self.read_offset = value.parse().ok(),
                    "CDDB Disc ID" => self.cddb_id = u32::from_str_radix(&value, 16).ok(),
                    "MusicBrainz Disc ID" => self.musicbrainz_id = Some(value),
                    "MusicBrainz lookup URL" => self.musicbrainz_lookup_url = Some(value),
                    _ => {}
                },
                Section::Toc => {
                    if key == "Start sector" {
                        start = value.parse().ok();
                    } else if key == "End sector" {
                        end = value.parse().ok();
                    }
                }
                Section::Tracks => match key {
                    "Test CRC" => test = u32::from_str_radix(&value, 16).ok(),
                    "Copy CRC" => copy = u32::from_str_radix(&value, 16).ok(),
                    "Status" => status = Some(value),
                    "AccurateRip v1" => ar_version = 1,
                    "AccurateRip v2" => ar_version = 2,
                    "Result" | "Confidence" | "Local CRC" | "Remote CRC" if ar_version != 0 => {
                        let mut current =
                            if ar_version == 1 { v1.clone() } else { v2.clone() }.unwrap_or_else(ArResult::empty);
                        match key {
                            "Result" => current.result = Some(value),
                            "Confidence" => current.confidence = value.parse().ok(),
                            "Local CRC" => current.local_crc = u32::from_str_radix(&value, 16).ok(),
                            _ => current.remote_crc = u32::from_str_radix(&value, 16).ok(),
                        }
                        if ar_version == 1 {
                            v1 = Some(current);
                        } else {
                            v2 = Some(current);
                        }
                    }
                    _ => {}
                },
            }
        }
        if section == Section::Toc {
            flush_toc(&mut self.toc, &number, &mut start, &mut end);
        }
        if section == Section::Tracks {
            flush_track(
                &mut self.tracks,
                &number,
                &mut test,
                &mut copy,
                &mut status,
                &mut v1,
                &mut v2,
                &mut ar_version,
            );
        }
    }
}

/// A single-quoted scalar doubles any quote inside it.
fn unquote(v: &str) -> String {
    let b = v.as_bytes();
    if b.len() >= 2 && b[0] == b'\'' && b[b.len() - 1] == b'\'' {
        v[1..v.len() - 1].replace("''", "'")
    } else if b.len() >= 2 && b[0] == b'"' && b[b.len() - 1] == b'"' {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}
