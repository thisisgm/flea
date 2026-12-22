//! Selection mutations invalidate the published slice. A still frame shares it in constant time.
use std::{
    cell::RefCell,
    fmt,
    ops::{Deref, DerefMut},
    rc::Rc,
};

#[derive(Default)]
pub(crate) struct Marks {
    rows: Vec<usize>,
    revision: u64,
    published: RefCell<(u64, Rc<[usize]>)>,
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
}
