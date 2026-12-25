//! Selection mutations invalidate the published slice. A still frame shares it in constant time.
use std::{
    cell::{Cell, RefCell},
    fmt,
    hash::{DefaultHasher, Hash, Hasher},
    ops::{Deref, DerefMut},
    rc::Rc,
};

#[derive(Default)]
pub(crate) struct Marks {
    rows: Vec<usize>,
    revision: u64,
    published: RefCell<(u64, Rc<[usize]>)>,
    print: Cell<Option<(u64, u64)>>,
}

impl fmt::Debug for Marks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.rows.fmt(formatter)
    }
}

impl Marks {
    pub(super) fn shared(&self, existing: Option<&Rc<[usize]>>) -> Rc<[usize]> {
        let mut published = self.published.borrow_mut();
        if published.0 != self.revision {
            let rows = existing
                .filter(|old| old.as_ref() == self.rows.as_slice())
                .cloned()
                .unwrap_or_else(|| Rc::from(self.rows.as_slice()));
            *published = (self.revision, rows);
        }
        Rc::clone(&published.1)
    }

    /// A print of the marked rows, read once per revision. The revision itself moves on an edit that changes no row, and two panes can share one.
    pub(crate) fn print(&self) -> u64 {
        if let Some((_, print)) = self.print.get().filter(|(at, _)| *at == self.revision) {
            return print;
        }
        let mut hasher = DefaultHasher::new();
        self.rows.hash(&mut hasher);
        let print = hasher.finish();
        self.print.set(Some((self.revision, print)));
        print
    }
}

impl Deref for Marks {
    type Target = Vec<usize>;

    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

impl DerefMut for Marks {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.revision = self.revision.wrapping_add(1);
        &mut self.rows
    }
}

impl<T> PartialEq<T> for Marks
where
    Vec<usize>: PartialEq<T>,
{
    fn eq(&self, other: &T) -> bool {
        self.rows.eq(other)
    }
}

impl<'a> IntoIterator for &'a Marks {
    type Item = &'a usize;
    type IntoIter = std::slice::Iter<'a, usize>;

    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter()
    }
}

impl super::PaneHost {
    pub(crate) fn prepare_input(&mut self, frame: crate::input::Frame) {
        if self.input.band.is_some() {
            self.input
                .prepare(frame, &mut self.selected, &mut self.pane.cursor);
        } else {
            self.input
                .prepare(frame, &mut Vec::new(), &mut self.pane.cursor);
        }
    }

    pub(crate) fn advance_input(&mut self, now: std::time::Instant) {
        if self.input.band.is_some() {
            self.input.advance(now, &mut self.pane, &mut self.selected);
        } else {
            self.input.advance(now, &mut self.pane, &mut Vec::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Marks;

    #[test]
    fn publishing_keeps_selection_identity_stable() {
        let mut marks = Marks::default();
        marks.push(2);
        let original = format!("{marks:?}");
        let published = marks.shared(None);
        marks.sort_unstable();
        marks.shared(Some(&published));
        assert_eq!(original, "[2]");
        assert_eq!(format!("{marks:?}"), original);
    }

    #[test]
    fn a_print_answers_whether_the_rows_changed_as_their_text_does() {
        let mut marks = Marks::default();
        let mut other = Marks::default();
        let mut seen: Vec<(String, u64)> = Vec::new();
        let mut look = |marks: &Marks| {
            let now = (format!("{marks:?}"), marks.print());
            for (text, print) in &seen {
                assert_eq!(*text == now.0, *print == now.1, "{text} against {}", now.0);
            }
            seen.push(now);
        };
        look(&marks);
        marks.extend([1, 2, 3]);
        look(&marks);
        marks.sort_unstable();
        look(&marks);
        marks.pop();
        look(&marks);
        marks.push(3);
        look(&marks);
        other.extend([1, 2, 4]);
        look(&other);
        other.clear();
        look(&other);
    }

    #[test]
    fn a_still_selection_is_read_once() {
        let mut marks = Marks::default();
        marks.push(2);
        let print = marks.print();
        // Past the revision on purpose: a second read of the rows would see this.
        marks.rows.push(3);
        assert_eq!(marks.print(), print);
        marks.push(4);
        assert_ne!(marks.print(), print);
    }
}
