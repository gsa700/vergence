//! The menu under Back and Forward: the pages that way, nearest first, then
//! the start page the tab was opened from, then all of history.

/// What a line of it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// To the page at this place in the web service's list.
    Page(u32),
    /// From the start page, to the page kept behind it.
    Kept,
    /// To the start page.
    Start,
    /// The history window.
    History,
}

/// The menu's lines, each with its words. `places`: the web service's list,
/// address and title; `more` past it. `kept`: on the start page, the page
/// kept behind it, which comes before them. `start`: past the last page is
/// the start page.
pub fn lines(
    places: &[(String, String)],
    more: bool,
    kept: Option<(String, String)>,
    start: bool,
    most: usize,
) -> Vec<(String, Line)> {
    let words = |(uri, title): &(String, String)| {
        let title = title.trim();
        if title.is_empty() { uri.clone() } else { title.to_string() }
    };
    let mut out: Vec<(String, Line)> = kept.iter().map(|k| (words(k), Line::Kept)).collect();
    out.extend(places.iter().enumerate().map(|(i, p)| (words(p), Line::Page(i as u32))));
    let all = !more && out.len() <= most;
    out.truncate(most);
    if start && all {
        out.push(("Start Page".into(), Line::Start));
    }
    out.push(("Show All History".into(), Line::History));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(n: usize) -> Vec<(String, String)> {
        (0..n).map(|i| (format!("https://example.org/{i}"), format!("Page {i}"))).collect()
    }

    #[test]
    fn pages_nearest_first_then_the_start_page_then_history() {
        let mut p = pages(2);
        p[1].1 = " ".into();
        let l = lines(&p, false, None, true, 15);
        assert_eq!(
            l,
            [
                ("Page 0".to_string(), Line::Page(0)),
                ("https://example.org/1".into(), Line::Page(1)),
                ("Start Page".into(), Line::Start),
                ("Show All History".into(), Line::History),
            ]
        );
        // Only the start page to go to.
        assert_eq!(lines(&[], false, None, true, 15).len(), 2);
    }

    #[test]
    fn more_than_fit_leaves_the_rest_to_history() {
        let l = lines(&pages(15), true, None, true, 15);
        assert_eq!(l.len(), 16);
        assert_eq!(l[14].1, Line::Page(14));
        assert!(l.iter().all(|l| l.1 != Line::Start), "the start page is further back than is listed");
        // All there are, and just as many as fit: the start page is next.
        assert_eq!(lines(&pages(15), false, None, true, 15)[15].1, Line::Start);
    }

    #[test]
    fn from_the_start_page_the_page_kept_behind_it_comes_first() {
        let l = lines(&pages(15), false, Some(("https://k.example/".into(), "Kept".into())), false, 15);
        assert_eq!(l[0], ("Kept".to_string(), Line::Kept));
        assert_eq!(l[1].1, Line::Page(0));
        assert_eq!(l.len(), 16);
    }
}
