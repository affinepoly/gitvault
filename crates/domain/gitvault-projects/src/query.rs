//! Cursor paging and the project list filter.
//!
//! Legacy pages projects and fields with `GH::Pagination::Cursor` and items
//! through Elasticsearch (`Search::Queries::MemexProjectItemQuery`). Here a
//! cursor is a row's sort key (project number, field position, item
//! position); the API crate makes it opaque.

/// Which slice of a sorted list to return.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorArgs {
    /// `{ first: n }` or `{ first: n, after: key }`.
    First { n: usize, after: Option<u64> },
    /// `{ last: n, before: key }`.
    Last { n: usize, before: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub has_previous: bool,
    pub has_next: bool,
}

impl<T> Page<T> {
    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page { items: self.items.into_iter().map(f).collect(), has_previous: self.has_previous, has_next: self.has_next }
    }
}

/// Pages `rows`, which must be sorted by `key` ascending.
pub fn paginate<T>(rows: Vec<T>, key: impl Fn(&T) -> u64, args: CursorArgs) -> Page<T> {
    let (lo, hi) = match args {
        CursorArgs::First { n, after } => {
            let start = after.map_or(0, |a| rows.partition_point(|r| key(r) <= a));
            (start, (start + n).min(rows.len()))
        }
        CursorArgs::Last { n, before } => {
            let end = rows.partition_point(|r| key(r) < before);
            (end.saturating_sub(n), end)
        }
    };
    let len = rows.len();
    let items: Vec<T> = rows.into_iter().skip(lo).take(hi - lo).collect();
    Page { items, has_previous: lo > 0, has_next: hi < len }
}

/// A parsed project list query (`Search::Queries::MemexProjectQuery`):
/// `is:open`, `is:closed`, `is:template`, and free text matched against the
/// title. Other qualifiers are ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectQuery {
    pub state: Option<bool>,
    pub template: bool,
    pub terms: Vec<String>,
}

impl ProjectQuery {
    pub fn parse(q: &str) -> Self {
        let mut out = Self::default();
        for tok in q.split_whitespace() {
            match tok.to_ascii_lowercase().as_str() {
                "is:open" => out.state = Some(true),
                "is:closed" => out.state = Some(false),
                "is:template" => out.template = true,
                t if t.contains(':') => {}
                t => out.terms.push(t.to_owned()),
            }
        }
        out
    }

    pub fn matches(&self, p: &crate::model::Project) -> bool {
        if let Some(open) = self.state {
            if open == p.closed() {
                return false;
            }
        }
        if self.template && !p.is_template {
            return false;
        }
        let title = p.display_title().to_lowercase();
        self.terms.iter().all(|t| title.contains(t.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paging() {
        let rows: Vec<u64> = (1..=10).collect();
        let p = paginate(rows.clone(), |r| *r, CursorArgs::First { n: 3, after: None });
        assert_eq!((p.items, p.has_previous, p.has_next), (vec![1, 2, 3], false, true));
        let p = paginate(rows.clone(), |r| *r, CursorArgs::First { n: 3, after: Some(8) });
        assert_eq!((p.items, p.has_previous, p.has_next), (vec![9, 10], true, false));
        let p = paginate(rows, |r| *r, CursorArgs::Last { n: 3, before: 4 });
        assert_eq!((p.items, p.has_previous, p.has_next), (vec![1, 2, 3], false, true));
    }

    #[test]
    fn query() {
        let q = ProjectQuery::parse("is:closed Road  owner:x");
        assert_eq!(q.state, Some(false));
        assert_eq!(q.terms, ["road"]);
    }
}
