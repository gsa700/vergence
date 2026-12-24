//! The Disc page: an empty tray, a disc being read, a drive with no offset,
//! and a disc whose release is chosen or described.
//!
//! The columns follow the Avalonia window: 420 wide, padded 28 across and
//! 32 down, the cover as wide as that column is inside the padding. That
//! padding is inside the scroll, so the bar sits in the right-hand padding
//! and the cover stays square. The right side is padded 40 across and 32
//! down, scrolls on its own, and keeps its buttons in sight.
//!
//! Nothing here opens a drive or a socket. The buttons are the page. The
//! cover is the picked release's, fetched by a worker. The catalog number
//! says it is being read until a worker has read it, and only then can a
//! release's barcode be said to match the disc.

use std::sync::Arc;
#[cfg(any(test, not(feature = "show")))]
use vergence_deadwax::drive::{OffsetCandidate, OffsetSearch};

use vergence_scene::Image;
use vergence_widgets::marks::Chip;
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Theme, button, chip, choice, column, field, label, panel, picture,
    radio, row, rule, scroll, space,
};

/// The side column, and the cover that fills it inside the padding.
pub(crate) const COLUMN_W: f32 = 420.0;
pub(crate) const COLUMN_PAD_H: f32 = 28.0;
pub(crate) const COLUMN_PAD_V: f32 = 32.0;
pub(crate) const COVER: f32 = COLUMN_W - 2.0 * COLUMN_PAD_H;

/// The right side's margins, and a release row's padding (14 down, 18 across).
pub(crate) const SIDE_H: f32 = 40.0;
pub(crate) const SIDE_V: f32 = 32.0;
pub(crate) const RELEASE_PAD: Padding = Padding::hv(14.0, 18.0);

pub(crate) const INSERT: &str = "Put a CD in the drive.";
/// The eject button with no disc in the tray. A disc uses [`EJECT`].
pub(crate) const OPEN_TRAY: &str = "Open tray";
pub(crate) const READING: &str = "Reading the disc...";
pub(crate) const MEASURE_HEADING: &str = "This drive's offset is not known yet";
pub(crate) const MEASURE: &str = "Measure the read offset from this disc";
pub(crate) const EJECT: &str = "Eject";
pub(crate) const AGAIN: &str = "Read the disc again";
pub(crate) const RIP: &str = "Rip disc";
/// Back on Disc after Stop. The tracks already written stay until removed.
/// Said when a rip was stopped. A normal build has not run one, so nothing reads this yet.
#[cfg_attr(not(any(test, feature = "show")), allow(dead_code))]
pub(crate) const STOPPED: &str = "Stopped. Rip it again, or eject it.";
pub(crate) const REMOVE_PARTIAL: &str = "Remove the partial album";

const SPEEDS: &[&str] = &["Full speed", "16x", "8x", "4x", "2x", "1x"];

const SPEED_HELP: &str = "If the disc shakes, cap the speed here and the rip reads it that slowly; try 4x first, \
then lower. The first scan always runs at the drive's own speed: that is how you hear that a disc needs it. \
The cap is noted in the rip log and stays until you change it.";

const READING_CHOICE: &str = "Reading: once when AccurateRip confirms it, else twice (Settings)";

const MEASURE_INTRO: &str = "Every drive hands the audio back a few samples early or late, always by the same \
amount. Deadwax reads one middle track of the disc in the drive and checks every offset against AccurateRip. \
The offset that matches is kept for this drive. A disc pressed more than once can match at more than one \
offset; then another disc rules some out. It takes a minute or two, it is done once, and it is remembered \
for this drive.";

const MEASURE_READY: &str = "A CD is in. Measure when you're ready.";

/// Said when one disc matched at more than one offset.
#[cfg(any(test, not(feature = "show")))]
pub(crate) const NEXT_CD: &str = "Take this CD out and put in a different well-known one. Measuring carries \
on by itself when it is in.";

/// What to do with the offsets this disc allowed, given what the earlier
/// discs allowed. A single candidate is the only one that may be saved.
/// Confidence never chooses.
#[cfg(any(test, not(feature = "show")))]
pub(crate) enum OffsetStep {
    /// This disc matched nothing. The earlier candidates stay.
    NoMatch {
        summary: String,
        /// Said with the summary. The window shows it; the unit test checks the summary.
        #[cfg_attr(test, allow(dead_code))]
        guidance: String,
    },
    /// Exactly one offset is left. Confidence and track travel with it and are not how it is chosen.
    Settled {
        offset: i32,
        #[allow(dead_code)]
        confidence: i32,
        #[allow(dead_code)]
        track: i32,
    },
    /// Still more than one. `kept` is what the next disc is checked against.
    /// `started_over` means this disc shared nothing with the one before.
    Narrow {
        kept: OffsetSearch,
        summary: String,
        guidance: String,
        #[cfg_attr(not(test), allow(dead_code))]
        started_over: bool,
    },
}

#[cfg(any(test, not(feature = "show")))]
pub(crate) fn combine_offsets(previous: Option<&OffsetSearch>, search: &OffsetSearch, cd: i32) -> OffsetStep {
    if search.candidates.is_empty() {
        return OffsetStep::NoMatch {
            summary: format!(
                "CD {cd}: not in AccurateRip well enough to measure from (no offset matched on track {}).",
                search.track
            ),
            guidance: format!("A big-selling album works best. {NEXT_CD}"),
        };
    }
    let combined = match previous {
        Some(prev) => prev.intersect(search),
        None => search.clone(),
    };
    if combined.candidates.is_empty() {
        return OffsetStep::Narrow {
            summary: format!(
                "CD {cd}: fits {}, none of which the CD before allowed; starting over from this one.",
                offsets_text(&search.candidates)
            ),
            guidance: NEXT_CD.into(),
            kept: search.clone(),
            started_over: true,
        };
    }
    if let Some(best) = combined.best() {
        return OffsetStep::Settled { offset: best.offset, confidence: best.confidence, track: best.track };
    }
    let unchanged = previous.is_some_and(|prev| combined.candidates.len() == prev.candidates.len());
    let summary = if previous.is_none() {
        format!("CD {cd}: fits {}, because its pressings differ by a few samples.", offsets_text(&search.candidates))
    } else if unchanged {
        format!(
            "CD {cd}: fits the same {} as before, so it could not narrow them down.",
            offsets_text(&combined.candidates)
        )
    } else {
        format!(
            "CD {cd}: fits {}; together with the CDs before, {} are left.",
            offsets_text(&search.candidates),
            offsets_text(&combined.candidates)
        )
    };
    let guidance = if unchanged {
        format!(
            "Discs from the same box set or label often have the same other pressings. A CD from a different \
label is more likely to narrow it down. {NEXT_CD}"
        )
    } else {
        format!("{} are still possible; another CD narrows them down. {NEXT_CD}", combined.candidates.len())
    };
    OffsetStep::Narrow { kept: combined, summary, guidance, started_over: false }
}

#[cfg(any(test, not(feature = "show")))]
fn offsets_text(candidates: &[OffsetCandidate]) -> String {
    match candidates {
        [one] => format!("offset {}", signed(one.offset)),
        many => {
            let list = many.iter().map(|candidate| signed(candidate.offset)).collect::<Vec<_>>().join(", ");
            format!("{} offsets ({list})", many.len())
        }
    }
}

#[cfg(any(test, not(feature = "show")))]
fn signed(offset: i32) -> String {
    if offset > 0 { format!("+{offset}") } else { offset.to_string() }
}

#[cfg(any(test, feature = "show"))]
const NOT_READ: &str = "Not read yet";

#[derive(Debug, Clone)]
pub(crate) enum Msg {
    Eject,
    Rip,
    Again,
    Measure,
    Speed(usize),
    Choose(usize),
    Link(String),
    UseLink,
    ToggleDescribe,
    Artist(String),
    YearText(String),
    Album(String),
    Track(usize, String),
    /// True: the album's first-release year. False: this edition's year.
    Year(bool),
    /// True: keep the set together. False: file the disc as its own album.
    Set(bool),
    /// The offer after a stop, once a folder was started. Clearing it does
    /// not delete a folder: this window has not written one.
    RemovePartial,
    /// The Rip page.
    ToggleLog,
    AskStop,
    /// The Intake page. A picture does not open a log, a folder, or the tray.
    ViewLog,
    OpenFolder,
    NextDisc,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Empty,
    Reading,
    Measure,
    Match,
    Nomatch,
}

/// What the bottom row draws. `rip` is absent, or present and whether it
/// can be pressed. Eject is always there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Actions {
    pub again: bool,
    pub measure: bool,
    pub rip: Option<bool>,
}

#[derive(Debug)]
pub(crate) struct Disc {
    pub page: Page,
    pub speed: usize,
    /// Set when a rip was stopped. Shown beside the buttons.
    pub notice: Option<String>,
    /// The folder a stopped rip had started, offered for removal.
    pub partial: Option<String>,
    /// Replaces the measure page's ready line once a disc has been measured
    /// and more than one offset is still possible. None on every other page.
    pub measure_note: Option<String>,
    /// The picked release's front cover, and the words in its place until
    /// one is here. Both are for a known disc only.
    pub cover: Option<Arc<Image>>,
    pub cover_note: Option<&'static str>,
}

#[derive(Debug)]
pub(crate) enum Page {
    Empty,
    /// A read in progress. A normal start has not read a drive; the picture
    /// build and the tests are what reach it.
    #[cfg_attr(not(any(test, feature = "show")), allow(dead_code))]
    Reading,
    /// A disc is in, and this drive has no saved offset.
    #[cfg_attr(not(any(test, feature = "show")), allow(dead_code))]
    Measure,
    /// A disc whose release is chosen or described.
    #[cfg_attr(not(any(test, feature = "show")), allow(dead_code))]
    Known(Box<Known>),
}

#[derive(Debug)]
struct Release {
    title: String,
    note: String,
    detail: String,
    barcode: bool,
    is_set: bool,
    /// Given by its link, so the disc's id is not on it.
    linked: bool,
}

#[derive(Debug)]
struct Track {
    number: String,
    length: String,
    title: String,
}

#[derive(Debug)]
struct Years {
    original: String,
    edition: String,
}

#[derive(Debug)]
pub(crate) struct Known {
    tracks: String,
    disc_type: String,
    before: String,
    catalog: String,
    disc_id: String,
    accuraterip: String,
    releases: Vec<Release>,
    chosen: Option<usize>,
    link: String,
    link_note: String,
    describe_open: bool,
    artist: String,
    year_text: String,
    album: String,
    track_rows: Vec<Track>,
    years: Option<Years>,
    use_original: bool,
    keep_set: Option<bool>,
    already: Option<String>,
    together: String,
    original_folder: String,
    edition_folder: String,
    /// The folder a real rip would write, when this page is not a picture.
    live_folder: Option<String>,
}

impl Disc {
    pub(crate) fn empty() -> Disc {
        Disc {
            page: Page::Empty,
            speed: 0,
            notice: None,
            partial: None,
            measure_note: None,
            cover: None,
            cover_note: None,
        }
    }
}

impl Page {
    #[cfg(test)]
    pub(crate) fn kind(&self) -> Kind {
        match self {
            Page::Empty => Kind::Empty,
            Page::Reading => Kind::Reading,
            Page::Measure => Kind::Measure,
            Page::Known(k) if k.releases.is_empty() => Kind::Nomatch,
            Page::Known(_) => Kind::Match,
        }
    }
}

/// `DEADWAX_SHOW`: empty (the default), reading, measure, match, nomatch.
/// Pictures of the page, compiled into the `show` build only. None of them
/// opens a drive.
#[cfg(any(test, feature = "show"))]
pub(crate) fn page_named(name: Option<&str>) -> Page {
    match name {
        Some("reading") => Page::Reading,
        Some("measure") => Page::Measure,
        Some("match") => Page::Known(Box::new(fixture_match())),
        Some("nomatch") => Page::Known(Box::new(fixture_nomatch())),
        _ => Page::Empty,
    }
}

/// The page at startup. A normal build is an empty tray and does not read
/// `DEADWAX_SHOW`. The `show` build does, for pictures. Neither opens a drive.
pub(crate) fn page_from_env() -> Page {
    #[cfg(feature = "show")]
    {
        page_named(std::env::var("DEADWAX_SHOW").ok().as_deref())
    }
    #[cfg(not(feature = "show"))]
    Page::Empty
}

/// With no disc, the button opens the tray. A disc ejects.
pub(crate) fn eject_label(page: &Page) -> &'static str {
    match page {
        Page::Empty => OPEN_TRAY,
        _ => EJECT,
    }
}

/// The centered heading. A known disc uses the release heading instead.
pub(crate) fn status(page: &Page) -> Option<&'static str> {
    match page {
        Page::Empty => Some(INSERT),
        Page::Reading => Some(READING),
        Page::Measure => Some(MEASURE_HEADING),
        Page::Known(_) => None,
    }
}

/// Where the cover goes, while there is none to show.
#[cfg(not(any(test, feature = "show")))]
pub(crate) const PICK_FOR_COVER: &str = "Pick a release to see its cover.";
#[cfg(not(any(test, feature = "show")))]
pub(crate) const FETCHING_COVER: &str = "Fetching the cover...";
#[cfg(not(any(test, feature = "show")))]
pub(crate) const NO_COVER_CAME: &str = "No cover could be fetched for this release.";

pub(crate) fn cover_words(page: &Page) -> &'static str {
    match page {
        Page::Empty => INSERT,
        Page::Reading => READING,
        Page::Measure => "A CD is in",
        Page::Known(_) => "No cover",
    }
}

pub(crate) fn actions(page: &Page) -> Actions {
    match page {
        Page::Empty | Page::Reading => Actions { again: false, measure: false, rip: None },
        Page::Measure => Actions { again: false, measure: true, rip: None },
        Page::Known(k) => Actions { again: true, measure: false, rip: Some(can_rip(k)) },
    }
}

pub(crate) fn can_rip(k: &Known) -> bool {
    if k.already.is_some() {
        return false;
    }
    let ready = k.chosen.is_some() || k.described();
    ready && !(k.set_applies() && k.keep_set.is_none())
}

impl Known {
    fn described(&self) -> bool {
        !self.artist.trim().is_empty() && !self.year_text.trim().is_empty() && !self.album.trim().is_empty()
    }

    fn set_applies(&self) -> bool {
        self.chosen.and_then(|i| self.releases.get(i)).is_some_and(|r| r.is_set)
    }

    /// The folder the rip would write. A set kept together uses the set's
    /// folder; filed as its own album, that album's folder, and the year
    /// follows the year chosen above.
    pub(crate) fn folder(&self) -> String {
        if let Some(place) = &self.live_folder {
            return place.clone();
        }
        if self.set_applies() && self.keep_set != Some(false) {
            return self.together.clone();
        }
        if self.years.is_some() && (self.set_applies() || self.chosen.is_some()) {
            return if self.use_original { self.original_folder.clone() } else { self.edition_folder.clone() };
        }
        if self.chosen.is_none() && self.described() {
            return format!("~/Music/{}/{} - {}", self.artist.trim(), self.year_text.trim(), self.album.trim());
        }
        "~/Music".into()
    }

    fn files_line(&self) -> String {
        let track = match self.track_rows.first() {
            Some(t) if !t.title.trim().is_empty() => format!("{} - {}.flac", t.number, t.title.trim()),
            Some(_) => "the first track's name is still blank".into(),
            None => "no tracks".into(),
        };
        format!("{track} · cue, playlist, log, toc and cover.jpg beside the music")
    }

    fn releases_heading(&self) -> String {
        let linked = self.releases.iter().filter(|release| release.linked).count();
        let last = if linked == 1 { "The last one is from your link." } else { "The last ones are from your links." };
        match (self.releases.len() - linked, linked) {
            (0, 0) => "This disc is not on any MusicBrainz release.".into(),
            (0, _) => "No MusicBrainz release has this disc ID yet. The disc's tracks match the one you linked.".into(),
            (1, 0) => "The MusicBrainz release that matches this disc ID.".into(),
            (1, _) => format!("One MusicBrainz release matches this disc ID. {last} Pick the one in your hands."),
            (n, 0) => format!("{n} MusicBrainz releases match this disc ID. Pick the one in your hands."),
            (n, _) => format!("{n} MusicBrainz releases match this disc ID. {last} Pick the one in your hands."),
        }
    }
}

/// Presses are remembered where they change what the page shows. None of
/// them opens a drive: the read, the measurement and the eject belong to
/// the parts that do that work.
pub(crate) fn update(disc: &mut Disc, message: Msg) {
    match message {
        Msg::Eject | Msg::Rip | Msg::Again | Msg::Measure => {}
        Msg::Speed(i) if i < SPEEDS.len() => disc.speed = i,
        Msg::Speed(_) => {}
        Msg::Choose(i) => {
            if let Page::Known(k) = &mut disc.page
                && k.releases.get(i).is_some()
            {
                k.chosen = Some(i);
            }
        }
        Msg::Link(text) => {
            if let Page::Known(k) = &mut disc.page {
                k.link = text;
                k.link_note.clear();
            }
        }
        // The live part looks it up. A picture has nowhere to ask.
        Msg::UseLink => {}
        Msg::ToggleDescribe => {
            if let Page::Known(k) = &mut disc.page {
                k.describe_open = !k.describe_open;
            }
        }
        Msg::Artist(text) => {
            if let Page::Known(k) = &mut disc.page {
                k.artist = text;
            }
        }
        Msg::YearText(text) => {
            if let Page::Known(k) = &mut disc.page {
                k.year_text = text;
            }
        }
        Msg::Album(text) => {
            if let Page::Known(k) = &mut disc.page {
                k.album = text;
            }
        }
        Msg::Track(i, title) => {
            if let Page::Known(k) = &mut disc.page
                && let Some(row) = k.track_rows.get_mut(i)
            {
                row.title = title;
            }
        }
        Msg::Year(original) => {
            if let Page::Known(k) = &mut disc.page {
                k.use_original = original;
            }
        }
        Msg::Set(keep) => {
            if let Page::Known(k) = &mut disc.page {
                k.keep_set = Some(keep);
            }
        }
        Msg::RemovePartial => disc.partial = None,
        Msg::ToggleLog | Msg::AskStop | Msg::ViewLog | Msg::OpenFolder | Msg::NextDisc => {}
    }
}

/// A release the Disc page can show. Built from a saved answer, not a picture.
#[cfg(any(test, not(feature = "show")))]
pub(crate) struct ShownRelease {
    pub title: String,
    pub note: String,
    pub detail: String,
    pub barcode: bool,
    pub is_set: bool,
}

/// The facts that change once the disc's codes have been read.
#[cfg(any(test, not(feature = "show")))]
pub(crate) struct ShownCodes {
    pub disc_type: String,
    pub before: String,
    pub catalog: String,
}

/// Puts them on a page already up. `matches` is each release's barcode mark,
/// in the order the page has them. What the person chose or typed stays.
#[cfg(any(test, not(feature = "show")))]
pub(crate) fn tell_codes(page: &mut Page, codes: ShownCodes, matches: &[bool]) {
    let Page::Known(known) = page else { return };
    known.disc_type = codes.disc_type;
    known.before = codes.before;
    known.catalog = codes.catalog;
    for (release, barcode) in known.releases.iter_mut().zip(matches) {
        release.barcode = *barcode;
    }
}

/// What a real disc puts on the page. None of these words are a fixture.
#[cfg(any(test, not(feature = "show")))]
pub(crate) struct ShownDisc {
    pub summary: String,
    pub codes: ShownCodes,
    pub disc_id: String,
    pub accuraterip: String,
    pub releases: Vec<ShownRelease>,
    pub tracks: Vec<(String, String, String)>,
    pub years: Option<(String, String)>,
    pub together: String,
    pub original_folder: String,
    pub edition_folder: String,
    pub already: Option<String>,
}

#[cfg(any(test, not(feature = "show")))]
pub(crate) fn known_disc(shown: ShownDisc) -> Page {
    let set = shown.releases.first().is_some_and(|release| release.is_set);
    let one = shown.releases.len() == 1;
    let none = shown.releases.is_empty();
    Page::Known(Box::new(Known {
        tracks: shown.summary,
        disc_type: shown.codes.disc_type,
        before: shown.codes.before,
        catalog: shown.codes.catalog,
        disc_id: shown.disc_id,
        accuraterip: shown.accuraterip,
        releases: shown
            .releases
            .into_iter()
            .map(|release| Release {
                title: release.title,
                note: release.note,
                detail: release.detail,
                barcode: release.barcode,
                is_set: release.is_set,
                linked: false,
            })
            .collect(),
        chosen: one.then_some(0),
        link: String::new(),
        link_note: String::new(),
        describe_open: none,
        artist: String::new(),
        year_text: String::new(),
        album: String::new(),
        track_rows: shown.tracks.into_iter().map(|(number, length, title)| Track { number, length, title }).collect(),
        years: shown.years.map(|(original, edition)| Years { original, edition }),
        use_original: true,
        keep_set: if set { None } else { Some(true) },
        already: shown.already,
        together: shown.together,
        original_folder: shown.original_folder,
        edition_folder: shown.edition_folder,
        live_folder: None,
    }))
}

/// Picks a release, with the years it offers. The year and the set question
/// belong to the release, so both start over when another one is picked.
#[cfg(any(test, not(feature = "show")))]
pub(crate) fn choose(page: &mut Page, index: usize, years: Option<(String, String)>) {
    let Page::Known(known) = page else { return };
    let Some(release) = known.releases.get(index) else { return };
    if known.chosen == Some(index) {
        return;
    }
    known.keep_set = if release.is_set { None } else { Some(true) };
    known.chosen = Some(index);
    known.years = years.map(|(original, edition)| Years { original, edition });
    known.use_original = true;
}

/// Adds the release a pasted link named, last in the list, and clears the
/// link. The number is its place, for [`choose`].
#[cfg(any(test, not(feature = "show")))]
pub(crate) fn add_release(page: &mut Page, release: ShownRelease) -> Option<usize> {
    let Page::Known(known) = page else { return None };
    known.releases.push(Release {
        title: release.title,
        note: release.note,
        detail: release.detail,
        barcode: release.barcode,
        is_set: release.is_set,
        linked: true,
    });
    known.link.clear();
    known.link_note.clear();
    Some(known.releases.len() - 1)
}

/// What is said under the link: that it is being looked up, or why it was refused.
#[cfg(any(test, not(feature = "show")))]
pub(crate) fn note_link(page: &mut Page, words: impl Into<String>) {
    if let Page::Known(known) = page {
        known.link_note = words.into();
    }
}

#[cfg(not(any(test, feature = "show")))]
pub(crate) fn link_text(page: &Page) -> &str {
    match page {
        Page::Known(known) => &known.link,
        _ => "",
    }
}

/// The folder lines, after the year or the set choice changes.
#[cfg(any(test, not(feature = "show")))]
pub(crate) fn retarget(
    page: &mut Page,
    together: String,
    original: String,
    edition: String,
    show: String,
    already: Option<String>,
) {
    if let Page::Known(known) = page {
        known.together = together;
        known.original_folder = original;
        known.edition_folder = edition;
        known.live_folder = Some(show);
        known.already = already;
    }
}

/// Whether this disc is already in the library. The path is filled in by a
/// worker; this only records the answer.
#[cfg(any(test, not(feature = "show")))]
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn set_already(page: &mut Page, already: Option<String>) {
    if let Page::Known(known) = page {
        known.already = already;
    }
}

#[cfg(not(any(test, feature = "show")))]
pub(crate) fn chosen_index(page: &Page) -> Option<usize> {
    match page {
        Page::Known(known) => known.chosen,
        _ => None,
    }
}

#[cfg(not(any(test, feature = "show")))]
pub(crate) fn keep_own(page: &Page) -> bool {
    match page {
        Page::Known(known) => known.keep_set == Some(false),
        _ => false,
    }
}

#[cfg(not(any(test, feature = "show")))]
pub(crate) fn use_original_year(page: &Page) -> bool {
    match page {
        Page::Known(known) => known.use_original,
        _ => true,
    }
}

/// Artist, year, album, and track titles typed by hand.
#[cfg(not(any(test, feature = "show")))]
pub(crate) struct Hand {
    pub artist: String,
    pub year: String,
    pub album: String,
    pub tracks: Vec<(i32, String)>,
}

#[cfg(not(any(test, feature = "show")))]
pub(crate) fn hand(page: &Page) -> Option<Hand> {
    let Page::Known(known) = page else { return None };
    if !known.described() {
        return None;
    }
    let tracks = known
        .track_rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let number = row.number.parse().unwrap_or((index + 1) as i32);
            let title = if row.title.trim().is_empty() { format!("Track {number}") } else { row.title.clone() };
            (number, title)
        })
        .collect();
    Some(Hand {
        artist: known.artist.trim().to_string(),
        year: known.year_text.trim().to_string(),
        album: known.album.trim().to_string(),
        tracks,
    })
}

/// `content_w` is the window's content width. The right column is the rest
/// of it, and its scroll is that wide, so the bar can sit in the padding
/// without narrowing the cards.
pub(crate) fn view(disc: &Disc, t: &Theme, content_w: f32) -> Element<Msg> {
    row(vec![side(disc, t), main_column(disc, t, content_w)]).width(Length::FILL).height(Length::FILL)
}

fn side(disc: &Disc, t: &Theme) -> Element<Msg> {
    let mut kids = vec![cover(disc, t)];
    if let Page::Known(k) = &disc.page {
        kids.push(rule());
        kids.push(facts(k));
    }
    kids.push(rule());
    kids.push(speed(disc, t));
    // Padding inside the scroll: the bar is drawn at the column's edge, in
    // that right-hand padding, and a fixed width keeps it from taking the
    // cover's points. The cover stays 364 by 364.
    panel(
        scroll(
            column(kids).spacing(20.0).padding(Padding::hv(COLUMN_PAD_V, COLUMN_PAD_H)).width(Length::Fixed(COLUMN_W)),
        )
        .width(Length::FILL)
        .height(Length::FILL),
    )
    .color(t.sidebar)
    .width(Length::Fixed(COLUMN_W))
    .height(Length::FILL)
}

fn cover(disc: &Disc, t: &Theme) -> Element<Msg> {
    let known = matches!(disc.page, Page::Known(_));
    if let Some(image) = disc.cover.as_ref().filter(|_| known) {
        return picture(Arc::clone(image))
            .width(Length::FILL)
            .height(Length::Fixed(COVER))
            .radius(4.0)
            .name("Front cover")
            .value("Cover");
    }
    let words = disc.cover_note.filter(|_| known).unwrap_or_else(|| cover_words(&disc.page));
    panel(label(words).dim().wrap().align(Align::Center).width(Length::FILL))
        .color(t.card)
        .radius(4.0)
        .align(Align::Center)
        .padding(Padding::all(32.0))
        .width(Length::FILL)
        .height(Length::Fixed(COVER))
        .name("Front cover")
}

fn facts(k: &Known) -> Element<Msg> {
    let rows = [
        ("Tracks", k.tracks.as_str(), false),
        ("Disc type", k.disc_type.as_str(), false),
        ("Before track 1", k.before.as_str(), false),
        ("Catalog", k.catalog.as_str(), true),
        ("MusicBrainz ID", k.disc_id.as_str(), true),
        ("AccurateRip", k.accuraterip.as_str(), false),
    ];
    column(
        rows.into_iter()
            .filter(|(_, value, _)| !value.is_empty())
            .map(|(name, value, mono)| {
                let mut v = label(value).size(13.0).wrap().width(Length::FILL);
                if mono {
                    v = v.mono();
                }
                if name == "MusicBrainz ID" {
                    v = v.size(12.0);
                }
                row(vec![label(name).size(13.0).dim().width(Length::Fixed(132.0)), v]).width(Length::FILL)
            })
            .collect(),
    )
    .spacing(10.0)
    .width(Length::FILL)
}

fn speed(disc: &Disc, _t: &Theme) -> Element<Msg> {
    column(vec![
        section("DRIVE SPEED"),
        choice(SPEEDS.iter().map(|s| (*s).to_string()).collect(), Some(disc.speed), Msg::Speed)
            .width(Length::Fixed(160.0))
            .name("Drive speed"),
        soft(SPEED_HELP),
        soft(READING_CHOICE),
    ])
    .spacing(8.0)
    .width(Length::FILL)
}

fn main_column(disc: &Disc, t: &Theme, content_w: f32) -> Element<Msg> {
    let buttons = button_row(disc, t);
    match &disc.page {
        Page::Known(k) => {
            // The scroll is as wide as this column. Its padding matches the
            // button row, so the cards end where Rip does and the bar runs
            // in the right-hand padding.
            let main_w = (content_w - COLUMN_W).max(0.0);
            column(vec![
                known_body(k, t, main_w),
                buttons.padding(Padding { top: 0.0, right: SIDE_H, bottom: SIDE_V, left: SIDE_H }),
            ])
            .spacing(24.0)
            .width(Length::FILL)
            .height(Length::FILL)
        }
        _ => column(vec![waiting(disc, t), buttons])
            .spacing(24.0)
            .padding(Padding { top: SIDE_V, right: SIDE_H, bottom: SIDE_V, left: SIDE_H })
            .width(Length::FILL)
            .height(Length::FILL),
    }
}

fn waiting(disc: &Disc, t: &Theme) -> Element<Msg> {
    let page = &disc.page;
    let mut kids = vec![space().height(Length::FILL)];
    if let Some(words) = status(page) {
        kids.push(label(words).size(20.0).weight(600).align(Align::Center));
    }
    if matches!(page, Page::Reading) {
        kids.push(meter(t, 0.35, READING));
    }
    if matches!(page, Page::Measure) {
        kids.push(soft(MEASURE_INTRO).size(16.0).align(Align::Center).max_width(600.0));
        kids.push(quiet(MEASURE, Msg::Measure));
        let ready = disc.measure_note.as_deref().unwrap_or(MEASURE_READY);
        kids.push(label(ready).dim().size(15.0).wrap().align(Align::Center).max_width(600.0));
    }
    kids.push(space().height(Length::FILL));
    column(kids).spacing(10.0).align(Align::Center).width(Length::FILL).height(Length::FILL)
}

fn known_body(k: &Known, t: &Theme, main_w: f32) -> Element<Msg> {
    let mut kids = vec![
        column(vec![section("WHICH RELEASE IS THIS?"), label(k.releases_heading()).dim().size(14.0).wrap()])
            .spacing(4.0)
            .width(Length::FILL),
    ];
    if !k.releases.is_empty() {
        kids.push(releases(k, t));
    }
    kids.push(link_row(k));
    kids.push(describe(k, t));
    if let Some(years) = &k.years {
        kids.push(year_card(k, years, t));
    }
    if k.set_applies() {
        kids.push(set_card(k, t));
    }
    kids.push(written_to(k, t));
    scroll(
        column(kids)
            .spacing(24.0)
            .padding(Padding { top: SIDE_V, right: SIDE_H, bottom: 0.0, left: SIDE_H })
            .width(Length::Fixed(main_w)),
    )
    .width(Length::FILL)
    .height(Length::FILL)
}

fn releases(k: &Known, t: &Theme) -> Element<Msg> {
    column(k.releases.iter().enumerate().map(|(i, release)| release_row(release, k.chosen == Some(i), i, t)).collect())
        .spacing(8.0)
        .width(Length::FILL)
        .name("Releases to choose from")
}

fn release_row(release: &Release, chosen: bool, index: usize, t: &Theme) -> Element<Msg> {
    let mut title = row(vec![label(&release.title).size(15.0).weight(600).wrap().width(Length::FILL)]);
    if !release.note.is_empty() {
        title = title.push(label(&release.note).dim().size(14.0));
    }
    let mut text = column(vec![title.spacing(8.0).width(Length::FILL), soft(&release.detail)]).spacing(3.0);
    text = text.width(Length::FILL);
    let mut marks = Vec::new();
    if release.barcode {
        marks.push(chip(t, "Barcode matches this disc", Chip::Good));
    }
    if release.is_set {
        marks.push(chip(t, "Box set", Chip::Warn));
    }
    let mut inner = row(vec![text]).spacing(14.0).width(Length::FILL).align(Align::Center);
    if !marks.is_empty() {
        inner = inner.push(column(marks).spacing(6.0).align(Align::End));
    }
    let spoken = release_spoken(release);
    button(inner)
        .padding(RELEASE_PAD)
        .width(Length::FILL)
        .look(if chosen { ButtonLook::Selected } else { ButtonLook::Normal })
        .on_press(Msg::Choose(index))
        .name(spoken)
}

fn release_spoken(release: &Release) -> String {
    let mut spoken =
        if release.note.is_empty() { release.title.clone() } else { format!("{}, {}", release.title, release.note) };
    if release.is_set {
        spoken.push_str(", box set");
    }
    spoken
}

fn link_row(k: &Known) -> Element<Msg> {
    let mut use_release = button(label("Use this release").size(14.0)).padding(Padding::hv(12.0, 20.0));
    if !k.link.trim().is_empty() {
        use_release = use_release.on_press(Msg::UseLink);
    }
    let mut kids = vec![
        soft("Not listed? Paste its MusicBrainz release link. The disc's tracks are checked against it."),
        row(vec![
            field(k.link.clone(), Msg::Link)
                .on_submit(Msg::UseLink)
                .placeholder("https://musicbrainz.org/release/…")
                .name("MusicBrainz release link")
                .width(Length::FILL)
                .height(Length::FILL),
            use_release.height(Length::FILL),
        ])
        .spacing(8.0)
        .align(Align::Center)
        .width(Length::FILL),
    ];
    if !k.link_note.is_empty() {
        kids.push(soft(&k.link_note));
    }
    column(kids).spacing(6.0).width(Length::FILL)
}

fn describe(k: &Known, t: &Theme) -> Element<Msg> {
    let mut kids = vec![
        button(label("Not on MusicBrainz? Describe it yourself").size(14.0))
            .padding(Padding::hv(8.0, 14.0))
            .on_press(Msg::ToggleDescribe),
    ];
    if k.describe_open {
        kids.push(describe_card(k, t));
    }
    column(kids).spacing(8.0).width(Length::FILL)
}

fn describe_card(k: &Known, t: &Theme) -> Element<Msg> {
    let mut tracks = Vec::new();
    for (i, row_t) in k.track_rows.iter().enumerate() {
        tracks.push(track_row(i, row_t));
    }
    panel(
        column(vec![
            row(vec![
                label("Artist").dim().size(13.0).width(Length::Fixed(90.0)),
                field(k.artist.clone(), Msg::Artist).name("Artist").width(Length::FILL),
                label("Year").dim().size(13.0),
                field(k.year_text.clone(), Msg::YearText).name("Year").width(Length::Fixed(80.0)),
            ])
            .spacing(10.0)
            .align(Align::Center)
            .width(Length::FILL),
            row(vec![
                label("Album").dim().size(13.0).width(Length::Fixed(90.0)),
                field(k.album.clone(), Msg::Album).name("Album").width(Length::FILL),
            ])
            .spacing(10.0)
            .align(Align::Center)
            .width(Length::FILL),
            column(tracks).spacing(4.0).width(Length::FILL),
            soft("Rips like any other disc: folder, tags, cue, log, AccurateRip. No MusicBrainz ids are written."),
        ])
        .spacing(10.0)
        .width(Length::FILL),
    )
    .color(t.card)
    .radius(8.0)
    .padding(Padding::hv(18.0, 20.0))
    .width(Length::FILL)
}

fn track_row(index: usize, track: &Track) -> Element<Msg> {
    let number = track.number.clone();
    row(vec![
        label(&track.number).dim().mono().size(13.0).align(Align::End).width(Length::Fixed(28.0)),
        label(&track.length).dim().mono().size(13.0).width(Length::Fixed(52.0)),
        field(track.title.clone(), move |title| Msg::Track(index, title))
            .name(format!("Title of track {number}"))
            .width(Length::FILL),
    ])
    .spacing(10.0)
    .align(Align::Center)
    .width(Length::FILL)
}

fn year_card(k: &Known, years: &Years, t: &Theme) -> Element<Msg> {
    let mut lines = vec![section("YEAR")];
    if let Some((first, second)) = year_choices(years) {
        lines.push(radio(k.use_original, first).on_press(Msg::Year(true)));
        lines.push(radio(!k.use_original, second).on_press(Msg::Year(false)));
    }
    lines.push(soft(year_note(k.use_original, years)));
    card(t, column(lines).spacing(8.0).width(Length::FILL))
}

/// The two radios, original year first, when the edition is a different year.
/// The same year has no choice: the note says they agree.
fn year_choices(years: &Years) -> Option<(String, String)> {
    (years.original != years.edition)
        .then(|| (format!("{}, the album's first release", years.original), format!("{}, this edition", years.edition)))
}

fn year_note(use_original: bool, years: &Years) -> String {
    if years.original == years.edition && !years.original.is_empty() {
        format!("{}: this edition and the album's first release agree.", years.original)
    } else if use_original {
        format!("The folder's year is {}, when the album first came out.", years.original)
    } else {
        format!("The folder's year is {}, the year of this edition.", years.edition)
    }
}

fn set_card(k: &Known, t: &Theme) -> Element<Msg> {
    card(
        t,
        column(vec![
            section("PART OF A SET"),
            soft("MusicBrainz lists this disc as one of a multi-disc set. How should it go into the library?"),
            radio(k.keep_set == Some(true), "Keep the set together, as it was sold").on_press(Msg::Set(true)),
            soft(
                "Filed as 'Set Name (Disc N of M)'. Music players show the whole set as one collection. \
Right for compilations, live boxes and anthologies.",
            ),
            radio(k.keep_set == Some(false), "File this disc as the album it originally was").on_press(Msg::Set(false)),
            soft(
                "For a set that bundles albums once sold on their own. The disc is refiled under that album's \
own name, year and cover, and players show it as that album, not as part of the set.",
            ),
        ])
        .spacing(8.0)
        .width(Length::FILL),
    )
}

fn written_to(k: &Known, t: &Theme) -> Element<Msg> {
    column(vec![
        section("WILL BE WRITTEN TO"),
        card(
            t,
            column(vec![
                label(k.folder()).mono().size(13.0).wrap(),
                label(k.files_line()).mono().dim().size(13.0).wrap(),
            ])
            .spacing(2.0)
            .width(Length::FILL),
        ),
    ])
    .spacing(10.0)
    .width(Length::FILL)
}

fn button_row(disc: &Disc, t: &Theme) -> Element<Msg> {
    let page = &disc.page;
    let actions = actions(page);
    let mut notes = Vec::new();
    if let Some(words) = &disc.notice {
        notes.push(label(words).color(t.red).wrap().width(Length::FILL));
    }
    if let Some(place) = &disc.partial {
        // The folder is the button's value: this toolkit has no tooltip.
        notes.push(quiet(REMOVE_PARTIAL, Msg::RemovePartial).value(place.clone()));
    }
    if let Page::Known(k) = page
        && let Some(place) = &k.already
    {
        notes.push(label(format!("Already in your library: {place}")).color(t.red).wrap().width(Length::FILL));
    }
    let lead =
        if notes.is_empty() { space().width(Length::FILL) } else { column(notes).spacing(8.0).width(Length::FILL) };
    let mut kids = vec![lead];
    if actions.again {
        kids.push(quiet(AGAIN, Msg::Again));
    }
    kids.push(quiet(eject_label(page), Msg::Eject));
    if let Some(on) = actions.rip {
        let mut rip = button(label(RIP).size(14.0).weight(700)).padding(Padding::hv(12.0, 28.0));
        if on {
            rip = rip.look(ButtonLook::Accent).on_press(Msg::Rip);
        }
        kids.push(rip);
    }
    row(kids).spacing(12.0).width(Length::FILL).align(Align::Center)
}

/// A bar for a read in progress: the track, and the accent along part of it.
/// Words go with it; the color is not the only carrier.
fn meter(t: &Theme, fraction: f32, name: &str) -> Element<Msg> {
    let width = 320.0;
    let filled = (width * fraction).clamp(0.0, width);
    panel(panel(space()).width(Length::Fixed(filled)).height(Length::Fixed(6.0)).color(t.accent).radius(3.0))
        .width(Length::Fixed(width))
        .height(Length::Fixed(6.0))
        .color(t.line)
        .radius(3.0)
        .name(name)
}

fn section(words: &str) -> Element<Msg> {
    label(words).size(12.0).weight(600).dim()
}

fn soft(words: impl Into<String>) -> Element<Msg> {
    label(words).dim().size(13.0).wrap().width(Length::FILL)
}

fn quiet(words: &str, message: Msg) -> Element<Msg> {
    button(label(words).size(14.0)).padding(Padding::hv(12.0, 20.0)).on_press(message)
}

fn card(t: &Theme, child: Element<Msg>) -> Element<Msg> {
    panel(child).color(t.card).radius(8.0).padding(Padding::hv(18.0, 20.0)).width(Length::FILL)
}

#[cfg(any(test, feature = "show"))]
fn harbor_tracks(titled: bool) -> Vec<Track> {
    const ROWS: &[(&str, &str, &str)] = &[
        ("01", "3:40", "Opening"),
        ("02", "4:12", "North Wind"),
        ("03", "5:01", "Harbor Light"),
        ("04", "3:55", "Low Tide"),
        ("05", "6:10", "The Channel"),
        ("06", "4:44", "Pilot"),
        ("07", "5:28", "Breakwater"),
        ("08", "8:02", "Home"),
    ];
    ROWS.iter()
        .map(|(number, length, title)| Track {
            number: (*number).into(),
            length: (*length).into(),
            title: if titled { (*title).into() } else { String::new() },
        })
        .collect()
}

#[cfg(any(test, feature = "show"))]
fn harbor(titled: bool) -> Known {
    Known {
        tracks: "8 · 41:12".into(),
        disc_type: "Pressed CD".into(),
        before: NOT_READ.into(),
        catalog: NOT_READ.into(),
        disc_id: "example-disc-not-on-musicbrainz".into(),
        accuraterip: "Checked when ripping".into(),
        releases: Vec::new(),
        chosen: None,
        link: String::new(),
        link_note: String::new(),
        describe_open: false,
        artist: String::new(),
        year_text: String::new(),
        album: String::new(),
        track_rows: harbor_tracks(titled),
        years: None,
        use_original: true,
        keep_set: None,
        already: None,
        together: "~/Music/Harbor/2019 - The Early Years (Disc 2 of 2)".into(),
        original_folder: "~/Music/Harbor/1998 - North Wind".into(),
        edition_folder: "~/Music/Harbor/2019 - North Wind".into(),
        live_folder: None,
    }
}

#[cfg(any(test, feature = "show"))]
fn fixture_match() -> Known {
    let mut known = harbor(true);
    known.releases = vec![
        Release {
            title: "North Wind".into(),
            note: "US · 2019-03-12".into(),
            detail: "Northshore · NW-019".into(),
            barcode: true,
            is_set: true,
            linked: false,
        },
        Release {
            title: "North Wind".into(),
            note: "GB · 1998-11-02".into(),
            detail: "Harbortone · HT-442".into(),
            barcode: false,
            is_set: false,
            linked: false,
        },
    ];
    known.chosen = Some(0);
    known.years = Some(Years { original: "1998".into(), edition: "2019".into() });
    known.keep_set = Some(true);
    known
}

#[cfg(any(test, feature = "show"))]
fn fixture_nomatch() -> Known {
    let mut known = harbor(false);
    known.describe_open = true;
    known
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> Theme {
        Theme::from_desktop(&vergence_widgets::desktop_text(), true, "[deadwax]")
    }

    #[test]
    fn the_cover_fills_the_column_inside_its_padding() {
        assert_eq!(COLUMN_W, 420.0);
        assert_eq!(COLUMN_PAD_H, 28.0);
        assert_eq!(COLUMN_PAD_V, 32.0);
        assert_eq!(COVER, 364.0);
        assert_eq!(SIDE_H, 40.0);
        assert_eq!(SIDE_V, 32.0);
        assert_eq!(RELEASE_PAD, Padding::hv(14.0, 18.0));
    }

    #[test]
    fn the_picture_names_pick_a_page_and_the_default_is_empty() {
        assert_eq!(page_named(None).kind(), Kind::Empty);
        assert_eq!(page_named(Some("reading")).kind(), Kind::Reading);
        assert_eq!(page_named(Some("measure")).kind(), Kind::Measure);
        assert_eq!(page_named(Some("match")).kind(), Kind::Match);
        assert_eq!(page_named(Some("nomatch")).kind(), Kind::Nomatch);
        assert_eq!(page_named(Some("other")).kind(), Kind::Empty);
    }

    #[test]
    fn an_empty_tray_says_to_put_a_cd_in_and_offers_no_rip() {
        let page = Page::Empty;
        assert_eq!(INSERT, "Put a CD in the drive.");
        assert_eq!(status(&page), Some(INSERT));
        assert_eq!(cover_words(&page), INSERT);
        assert_eq!(eject_label(&page), OPEN_TRAY);
        assert_eq!(eject_label(&Page::Measure), EJECT);
        assert_eq!(eject_label(&Page::Known(Box::new(fixture_match()))), EJECT);
        let actions = actions(&page);
        assert!(!actions.again);
        assert!(!actions.measure);
        assert_eq!(actions.rip, None);
    }

    #[test]
    fn the_measure_page_has_its_button_and_no_rip() {
        let page = Page::Measure;
        assert_eq!(status(&page), Some(MEASURE_HEADING));
        assert!(actions(&page).measure);
        assert_eq!(actions(&page).rip, None);
        assert!(MEASURE_INTRO.contains("AccurateRip"));
    }

    #[test]
    fn a_chosen_set_can_be_ripped_and_names_the_set_folder() {
        let known = fixture_match();
        assert!(can_rip(&known));
        assert_eq!(known.folder(), "~/Music/Harbor/2019 - The Early Years (Disc 2 of 2)");
        assert!(known.files_line().contains("01 - Opening.flac"));
        assert_eq!(known.releases_heading(), "2 MusicBrainz releases match this disc ID. Pick the one in your hands.");
        assert_eq!(actions(&Page::Known(Box::new(known))).rip, Some(true));
    }

    #[test]
    fn filing_the_set_as_its_own_album_uses_that_folder() {
        let mut known = fixture_match();
        known.keep_set = Some(false);
        assert_eq!(known.folder(), "~/Music/Harbor/1998 - North Wind");
        known.use_original = false;
        assert_eq!(known.folder(), "~/Music/Harbor/2019 - North Wind");
        assert!(can_rip(&known));
    }

    #[test]
    fn a_set_with_no_answer_cannot_be_ripped() {
        let mut known = fixture_match();
        known.keep_set = None;
        assert!(!can_rip(&known));
        assert_eq!(actions(&Page::Known(Box::new(known))).rip, Some(false));
    }

    #[test]
    fn a_disc_already_in_the_library_cannot_be_ripped() {
        let mut known = fixture_match();
        known.already = Some("Harbor/2019 - The Early Years (Disc 2 of 2)".into());
        assert!(!can_rip(&known));
    }

    #[test]
    fn no_release_stays_off_until_the_description_is_filled() {
        let known = fixture_nomatch();
        assert!(!can_rip(&known));
        assert!(known.describe_open);
        assert_eq!(known.folder(), "~/Music");
        assert_eq!(known.releases_heading(), "This disc is not on any MusicBrainz release.");
        assert_eq!(actions(&Page::Known(Box::new(known))).rip, Some(false));

        let mut known = fixture_nomatch();
        known.artist = "Harbor".into();
        known.year_text = "1998".into();
        known.album = "North Wind".into();
        assert!(can_rip(&known));
        assert_eq!(known.folder(), "~/Music/Harbor/1998 - North Wind");
    }

    #[test]
    fn pressing_the_buttons_does_not_leave_the_page() {
        let mut disc = Disc { page: Page::Measure, ..Disc::empty() };
        update(&mut disc, Msg::Measure);
        update(&mut disc, Msg::Eject);
        assert_eq!(disc.page.kind(), Kind::Measure);

        let mut disc = Disc { page: Page::Known(Box::new(fixture_match())), ..Disc::empty() };
        update(&mut disc, Msg::Rip);
        update(&mut disc, Msg::Again);
        assert_eq!(disc.page.kind(), Kind::Match);
        if let Page::Known(k) = &disc.page {
            assert_eq!(k.folder(), "~/Music/Harbor/2019 - The Early Years (Disc 2 of 2)");
        }

        update(&mut disc, Msg::Set(false));
        update(&mut disc, Msg::Year(false));
        if let Page::Known(k) = &disc.page {
            assert_eq!(k.folder(), "~/Music/Harbor/2019 - North Wind");
        }
        update(&mut disc, Msg::UseLink);
        if let Page::Known(k) = &disc.page {
            assert!(k.link_note.is_empty(), "an empty link is not looked up");
        }
    }

    #[test]
    fn another_release_brings_its_own_years_and_set_question() {
        let shown = |title: &str, is_set: bool| ShownRelease {
            title: title.into(),
            note: String::new(),
            detail: String::new(),
            barcode: false,
            is_set,
        };
        let mut page = Page::Known(Box::new(fixture_nomatch()));
        note_link(&mut page, "Looking");
        let alone = add_release(&mut page, shown("North Wind", false)).unwrap();
        choose(&mut page, alone, Some(("1998".into(), "2004".into())));
        let Page::Known(k) = &mut page else { panic!() };
        assert!(k.link_note.is_empty());
        assert!(k.releases_heading().starts_with("No MusicBrainz release has this disc ID"));
        assert_eq!(k.keep_set, Some(true));
        assert!(can_rip(k));
        k.use_original = false;

        let boxed = add_release(&mut page, shown("The Early Years", true)).unwrap();
        choose(&mut page, boxed, Some(("2019".into(), "2019".into())));
        let Page::Known(k) = &mut page else { panic!() };
        assert_eq!(k.years.as_ref().map(|years| years.original.as_str()), Some("2019"));
        assert!(k.use_original && k.keep_set.is_none() && !can_rip(k), "a set asks before it is ripped");
        k.keep_set = Some(false);
        // The one already picked keeps its answers.
        choose(&mut page, boxed, None);
        let Page::Known(k) = &page else { panic!() };
        assert!(k.keep_set == Some(false) && k.years.is_some());
        choose(&mut page, 9, None);
        let Page::Known(k) = &page else { panic!() };
        assert_eq!(k.chosen, Some(boxed));
    }

    #[test]
    fn the_pages_build() {
        let theme = theme();
        for page in [
            page_named(None),
            page_named(Some("reading")),
            page_named(Some("measure")),
            page_named(Some("match")),
            page_named(Some("nomatch")),
        ] {
            let disc = Disc { page, ..Disc::empty() };
            let _ = view(&disc, &theme, 1200.0);
        }
    }

    #[test]
    fn a_stopped_rip_says_so_and_the_offer_can_be_cleared() {
        let mut disc = Disc {
            page: page_named(Some("match")),
            notice: Some(STOPPED.into()),
            partial: Some("~/Music/Harbor/2019 - The Early Years (Disc 2 of 2)".into()),
            ..Disc::empty()
        };
        let _ = view(&disc, &theme(), 1200.0);
        update(&mut disc, Msg::RemovePartial);
        assert!(disc.partial.is_none());
        assert_eq!(disc.notice.as_deref(), Some(STOPPED));
    }

    fn codes(catalog: &str) -> ShownCodes {
        ShownCodes { disc_type: "Audio CD".into(), before: "None".into(), catalog: catalog.into() }
    }

    #[test]
    fn the_codes_arrive_on_the_page_and_change_nothing_the_person_did() {
        let release = |title: &str| ShownRelease {
            title: title.into(),
            note: String::new(),
            detail: String::new(),
            barcode: false,
            is_set: false,
        };
        let mut page = known_disc(ShownDisc {
            summary: "2 · 3:00".into(),
            codes: codes("Reading…"),
            disc_id: "disc".into(),
            accuraterip: String::new(),
            releases: vec![release("First"), release("Second")],
            tracks: Vec::new(),
            years: None,
            together: String::new(),
            original_folder: String::new(),
            edition_folder: String::new(),
            already: None,
        });
        let Page::Known(known) = &mut page else { panic!("known") };
        known.chosen = Some(0);
        known.artist = "Typed".into();
        tell_codes(&mut page, codes("0123456789012"), &[false, true]);
        let Page::Known(known) = &page else { panic!("known") };
        assert_eq!(known.catalog, "0123456789012");
        assert_eq!(known.releases.iter().map(|r| r.barcode).collect::<Vec<_>>(), [false, true]);
        assert_eq!((known.chosen, known.artist.as_str()), (Some(0), "Typed"));
    }

    #[test]
    fn a_real_disc_can_be_ripped_until_the_folder_is_already_there() {
        let page = known_disc(ShownDisc {
            summary: "2 · 3:00".into(),
            codes: codes("Reading…"),
            disc_id: "disc".into(),
            accuraterip: "one pressing".into(),
            releases: vec![ShownRelease {
                title: "Mechanical".into(),
                note: "US · 1986".into(),
                detail: String::new(),
                barcode: false,
                is_set: false,
            }],
            tracks: vec![("01".into(), "1:30".into(), "EZ".into())],
            years: Some(("1986".into(), "1986".into())),
            together: "/tmp/library/Act/1986 - Mechanical".into(),
            original_folder: "/tmp/library/Act/1986 - Mechanical".into(),
            edition_folder: "/tmp/library/Act/1986 - Mechanical".into(),
            already: None,
        });
        let Page::Known(known) = &page else { panic!("known") };
        assert!(can_rip(known));
        assert_eq!(known.folder(), "/tmp/library/Act/1986 - Mechanical");
        let years = known.years.as_ref().expect("years");
        assert!(known.use_original);
        assert!(year_choices(years).is_none());
        assert_eq!(year_note(true, years), "1986: this edition and the album's first release agree.");
        let mut page = page;
        retarget(
            &mut page,
            "/tmp/library/Act/1986 - Mechanical".into(),
            "/tmp/library/Act/1986 - Mechanical".into(),
            "/tmp/library/Act/1986 - Mechanical".into(),
            "/tmp/library/Act/1986 - Mechanical".into(),
            Some("/tmp/library/Act/1986 - Mechanical".into()),
        );
        let Page::Known(known) = &page else { panic!("known") };
        assert!(!can_rip(known));
        let _ = view(&Disc { page, ..Disc::empty() }, &theme(), 1200.0);
    }

    #[test]
    fn a_reissue_offers_the_first_release_then_this_edition() {
        let page = known_disc(ShownDisc {
            summary: "12 · 62:28".into(),
            codes: codes("Reading…"),
            disc_id: "disc".into(),
            accuraterip: "one pressing".into(),
            releases: vec![ShownRelease {
                title: "Hysteria".into(),
                note: "US · 2017-08-04".into(),
                detail: String::new(),
                barcode: false,
                is_set: false,
            }],
            tracks: vec![("01".into(), "5:42".into(), "Women".into())],
            years: Some(("1987".into(), "2017".into())),
            together: "/tmp/library/Act/1987 - Hysteria".into(),
            original_folder: "/tmp/library/Act/1987 - Hysteria".into(),
            edition_folder: "/tmp/library/Act/2017 - Hysteria".into(),
            already: None,
        });
        let Page::Known(known) = &page else { panic!("known") };
        assert!(known.use_original);
        let years = known.years.as_ref().expect("years");
        assert_eq!(
            year_choices(years).as_ref().map(|(first, second)| (first.as_str(), second.as_str())),
            Some(("1987, the album's first release", "2017, this edition"))
        );
        assert_eq!(year_note(true, years), "The folder's year is 1987, when the album first came out.");
        assert_eq!(year_note(false, years), "The folder's year is 2017, the year of this edition.");
        let _ = view(&Disc { page, ..Disc::empty() }, &theme(), 1200.0);
    }

    fn search(offsets: &[i32]) -> vergence_deadwax::drive::OffsetSearch {
        vergence_deadwax::drive::OffsetSearch {
            disc_id: "disc".into(),
            track: 3,
            pressings: 2,
            candidates: offsets
                .iter()
                .map(|offset| vergence_deadwax::drive::OffsetCandidate { offset: *offset, confidence: 200, track: 3 })
                .collect(),
        }
    }

    #[test]
    fn several_offsets_wait_for_another_disc_and_never_pick_by_confidence() {
        let first = search(&[667, 655, 575]);
        let step = combine_offsets(None, &first, 1);
        let OffsetStep::Narrow { kept, summary, guidance, started_over } = step else { panic!("narrow") };
        assert!(!started_over);
        assert_eq!(kept.candidates.len(), 3);
        assert!(summary.contains("3 offsets (+667, +655, +575)"), "{summary}");
        assert!(guidance.contains("3 are still possible"), "{guidance}");
        assert!(guidance.contains(NEXT_CD));

        let second = search(&[667, 655]);
        let step = combine_offsets(Some(&first), &second, 2);
        let OffsetStep::Narrow { kept, summary, .. } = step else { panic!("still two") };
        assert_eq!(kept.candidates.iter().map(|c| c.offset).collect::<Vec<_>>(), vec![667, 655]);
        assert!(summary.contains("2 offsets (+667, +655)"), "{summary}");
        assert!(kept.best().is_none());

        let third = search(&[667]);
        let step = combine_offsets(Some(&kept), &third, 3);
        let OffsetStep::Settled { offset, .. } = step else { panic!("settled") };
        assert_eq!(offset, 667);

        let other = search(&[100, 200]);
        let step = combine_offsets(Some(&first), &other, 2);
        let OffsetStep::Narrow { kept, summary, started_over, .. } = step else { panic!("over") };
        assert!(started_over);
        assert!(summary.contains("none of which the CD before allowed"), "{summary}");
        assert_eq!(kept.candidates.len(), 2);

        let same = search(&[667, 655, 575]);
        let step = combine_offsets(Some(&first), &same, 2);
        let OffsetStep::Narrow { guidance, .. } = step else { panic!("same") };
        assert!(guidance.contains("same box set or label"), "{guidance}");

        let step = combine_offsets(Some(&first), &search(&[]), 2);
        let OffsetStep::NoMatch { summary, .. } = step else { panic!("none") };
        assert!(summary.contains("no offset matched on track 3"), "{summary}");
    }
}
