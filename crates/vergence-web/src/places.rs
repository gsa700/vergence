//! The pages Back and Forward can reach, nearest first (the list under a
//! browser's Back button): the view's own history, joined with the trail
//! behind a resumed trail's page, in the order the buttons would go through
//! them (`WebView::back`, `WebView::forward`).

/// One of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub uri: String,
    pub title: String,
    pub reach: Reach,
}

/// How a view gets there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// The entry of its own history so many on from the one it is at (back:
    /// less than 0).
    Entry(i32),
    /// Along the trail: from the entry a resumed trail's page is in, so many
    /// back (0: at it), through these addresses, the last the page's own.
    Behind { floor: usize, through: Vec<String> },
    /// So many of the pages stepped back from along the trail.
    Ahead(usize),
}

/// Back's: `own`, the view's own history (address and title, nearest
/// first); `floor`, how many back the resumed trail's page is (0: the view
/// is at it); `behind`, the trail's pages that led to that one, nearest
/// first. The `over` entries beyond the floor's are the trail's too, passed over
/// (WebView's). The trail's come between that page and what was open before the
/// trail was resumed.
pub fn back(
    own: Vec<(String, String)>,
    floor: Option<usize>,
    over: usize,
    behind: Vec<(String, String)>,
) -> Vec<Place> {
    let mut out = Vec::with_capacity(own.len() + behind.len());
    let mut through = Vec::new();
    let mut trail = floor.map(|floor| {
        behind
            .into_iter()
            .map(|(uri, title)| {
                through.push(uri.clone());
                Place { uri, title, reach: Reach::Behind { floor, through: through.clone() } }
            })
            .collect::<Vec<_>>()
    });
    for (i, (uri, title)) in own.into_iter().enumerate() {
        if floor == Some(i) {
            out.extend(trail.take().unwrap_or_default());
        }
        if floor.is_some_and(|f| (f..f + over).contains(&i)) {
            continue;
        }
        out.push(Place { uri, title, reach: Reach::Entry(-(i as i32) - 1) });
    }
    // The page is the last of them, or further back than `own` was read.
    if floor == Some(out.len()) {
        out.extend(trail.take().unwrap_or_default());
    }
    out
}

/// Forward's: the pages of the trail stepped back from (`ahead`, nearest
/// first), then the view's own history.
pub fn forward(own: Vec<(String, String)>, ahead: Vec<(String, String)>) -> Vec<Place> {
    let place = |(uri, title), reach| Place { uri, title, reach };
    let ahead = ahead.into_iter().enumerate().map(|(i, p)| place(p, Reach::Ahead(i + 1)));
    ahead.chain(own.into_iter().enumerate().map(|(i, p)| place(p, Reach::Entry(i as i32 + 1)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(names: &[&str]) -> Vec<(String, String)> {
        names.iter().map(|n| (n.to_string(), n.to_uppercase())).collect()
    }

    fn uris(p: &[Place]) -> Vec<&str> {
        p.iter().map(|p| p.uri.as_str()).collect()
    }

    fn behind(floor: usize, through: &[&str]) -> Reach {
        Reach::Behind { floor, through: through.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn a_views_own_history_nearest_first() {
        let b = back(pages(&["c", "b", "a"]), None, 0, pages(&["not", "asked"]));
        assert_eq!(uris(&b), ["c", "b", "a"]);
        assert_eq!(b[2].reach, Reach::Entry(-3));
        assert_eq!(b[2].title, "A");
        assert_eq!(forward(pages(&["e", "f"]), Vec::new())[1].reach, Reach::Entry(2));
        assert!(back(Vec::new(), None, 0, Vec::new()).is_empty());
        assert!(forward(Vec::new(), Vec::new()).is_empty());
    }

    #[test]
    fn a_resumed_trails_pages_come_before_what_was_open_before_it() {
        // At the resumed page itself.
        let b = back(pages(&["before"]), Some(0), 0, pages(&["two", "one"]));
        assert_eq!(uris(&b), ["two", "one", "before"]);
        assert_eq!(b[0].reach, behind(0, &["two"]));
        assert_eq!(b[1].reach, behind(0, &["two", "one"]));
        assert_eq!(b[2].reach, Reach::Entry(-1));
        // Gone on from it by two links: it is the second back.
        let b = back(pages(&["four", "three", "before"]), Some(2), 0, pages(&["two", "one"]));
        assert_eq!(uris(&b), ["four", "three", "two", "one", "before"]);
        assert_eq!(b[3].reach, behind(2, &["two", "one"]));
        assert_eq!(b[4].reach, Reach::Entry(-3));
        // Nothing was open before it.
        let b = back(pages(&["three"]), Some(1), 0, pages(&["two"]));
        assert_eq!(uris(&b), ["three", "two"]);
        assert_eq!(uris(&back(Vec::new(), Some(0), 0, pages(&["two"]))), ["two"]);
        // Further back than was read: none of the trail's yet.
        assert_eq!(uris(&back(pages(&["x"]), Some(5), 0, pages(&["two"]))), ["x"]);
    }

    #[test]
    fn entries_of_pages_stepped_away_from_are_passed_over() {
        let b = back(pages(&["three", "file", "before"]), Some(0), 2, pages(&["one"]));
        assert_eq!(uris(&b), ["one", "before"]);
        assert_eq!(b[1].reach, Reach::Entry(-3));
        let b = back(pages(&["four", "three", "before"]), Some(1), 1, pages(&["one"]));
        assert_eq!(uris(&b), ["four", "one", "before"]);
        assert_eq!(uris(&back(pages(&["three"]), Some(0), 1, Vec::new())), [] as [&str; 0]);
    }

    #[test]
    fn forward_goes_along_the_trail_then_on_in_the_views_own_history() {
        let f = forward(Vec::new(), pages(&["two", "three"]));
        assert_eq!(uris(&f), ["two", "three"]);
        assert_eq!(f[1].reach, Reach::Ahead(2));
        let f = forward(pages(&["four", "five"]), pages(&["two", "three"]));
        assert_eq!(uris(&f), ["two", "three", "four", "five"]);
        assert_eq!(f[3].reach, Reach::Entry(2));
    }
}
