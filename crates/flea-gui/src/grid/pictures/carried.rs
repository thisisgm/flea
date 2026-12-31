//! Completed pictures remain reusable across query generations in the same folder, and across a visit to another.
use super::{Map, Slot};
use crate::list::pane::Held;
use foldhash::HashMap;
use std::collections::{hash_map::Entry, VecDeque};

/// The folders a pane just left whose visible pictures stay ready: Back and Forward, or down and up again.
const LEFT_FOLDERS: usize = 2;

/// A left folder's visible pictures, which its next listing takes back when their names, sizes and times still match.
pub(super) struct Left {
    path: String,
    slots: VecDeque<Slot>,
}

impl Left {
    pub(super) fn slots(&self) -> &VecDeque<Slot> {
        &self.slots
    }
}

impl Map {
    pub(super) fn follow(&mut self, held: &Held, path: &str) {
        let mut kept = VecDeque::new();
        if path == self.path {
            kept = std::mem::take(&mut self.carried);
            for row in std::mem::take(&mut self.order) {
                if let Some(mut slot @ Slot::Ready { .. }) = self.slots.remove(&row) {
                    if let Slot::Ready { redecoding, .. } = &mut slot {
                        *redecoding = None;
                    }
                    kept.push_back(slot);
                }
            }
        } else {
            self.names.clear();
            if let Some(at) = self.left.iter().position(|left| left.path == path) {
                kept = self
                    .left
                    .remove(at)
                    .map(|left| left.slots)
                    .unwrap_or_default();
            }
            self.leave_folder();
        }
        self.clear();
        self.listing = held.listing;
        self.path = path.to_owned();
        if let Some(pending) = self
            .pending_class
            .take()
            .filter(|(answered, _)| answered == path)
        {
            self.class = Some(pending);
        }
        self.restore_records(held, kept);
        self.sweep_faded();
    }

    // Only what the last frame drew is worth its share of the cap; every other picture goes with the folder.
    fn leave_folder(&mut self) {
        let mut slots = VecDeque::new();
        let drawn = self
            .drawn
            .as_ref()
            .map_or_else(Vec::new, |want| want.rows());
        for row in drawn {
            if !matches!(self.slots.get(&row), Some(Slot::Ready { .. })) {
                continue;
            }
            if let Some(mut slot) = self.slots.remove(&row) {
                if let Slot::Ready { redecoding, .. } = &mut slot {
                    *redecoding = None;
                }
                slots.push_back(slot);
            }
        }
        if slots.is_empty() {
            return;
        }
        let path = self.path.clone();
        while let Some(at) = self.left.iter().position(|left| left.path == path) {
            self.retire_left(at);
        }
        self.left.push_back(Left { path, slots });
        while self.left.len() > LEFT_FOLDERS {
            self.retire_left(0);
        }
    }

    fn retire_left(&mut self, at: usize) {
        for slot in self.left.remove(at).into_iter().flat_map(|left| left.slots) {
            if let Slot::Ready { picture, .. } = slot {
                self.retire(&picture);
            }
        }
    }

    pub(super) fn forget_left(&mut self) {
        while !self.left.is_empty() {
            self.retire_left(0);
        }
    }

    pub(super) fn left_len(&self) -> usize {
        self.left.iter().map(|left| left.slots.len()).sum()
    }

    /// Drops left folders' pictures above the active surface's ceiling, as the pane's own offscreen ones go.
    pub(super) fn retire_oversized_left(&mut self, edge: u32) {
        for mut left in std::mem::take(&mut self.left) {
            for slot in std::mem::take(&mut left.slots) {
                match &slot {
                    Slot::Ready { picture, .. }
                        if super::decode::oversized(picture.decoded(), Some(edge)) =>
                    {
                        self.retire(picture);
                    }
                    _ => left.slots.push_back(slot),
                }
            }
            if !left.slots.is_empty() {
                self.left.push_back(left);
            }
        }
    }

    pub(super) fn restore(&mut self, held: &Held) {
        if !self.carried.is_empty() {
            let kept = std::mem::take(&mut self.carried);
            self.restore_records(held, kept);
        }
    }

    fn restore_records(&mut self, held: &Held, kept: VecDeque<Slot>) {
        if kept.is_empty() {
            return;
        }
        let at: HashMap<&str, usize> = held
            .rows
            .iter()
            .enumerate()
            .map(|(offset, facts)| (facts.name.as_str(), held.index_at(offset)))
            .collect();
        for slot in kept {
            let Slot::Ready { ref picture, .. } = slot else {
                continue;
            };
            let destination = at.get(picture.identity.name.as_str()).copied();
            if destination.is_some_and(|row| {
                held.row(row)
                    .is_none_or(|facts| !picture.identity.is(facts))
            }) {
                self.retire(picture);
                continue;
            }
            if let Some(row) = destination
                && let Entry::Vacant(entry) = self.slots.entry(row)
            {
                self.order.push_back(row);
                entry.insert(slot);
                continue;
            }
            self.carried.push_back(slot);
        }
    }

    /// Lets go of the picture the open folder can best spare, the oldest left folder's first, and says the pixels it held.
    pub(super) fn evict_spare(&mut self) -> Option<u64> {
        let slot = match self.left.front_mut() {
            Some(left) => left.slots.pop_front(),
            None => self.carried.pop_front(),
        }?;
        if self.left.front().is_some_and(|left| left.slots.is_empty()) {
            self.left.pop_front();
        }
        let freed = slot.pixels();
        if let Slot::Ready { picture, .. } = slot {
            self.retire(&picture);
        }
        Some(freed)
    }

    pub(super) fn evict_carried(&mut self) -> bool {
        let Some(slot) = self.carried.pop_front() else {
            return false;
        };
        if let Slot::Ready { picture, .. } = slot {
            self.retire(&picture);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::element::{Identity, PictureKind, Thumbnail};
    use flea::protocol::RowFacts;

    use std::sync::Arc;

    fn picture(name: &str) -> Slot {
        Slot::Ready {
            file: String::new(),
            image: true,
            capped: None,
            redecoding: None,
            picture: Arc::new(Thumbnail {
                identity: Identity {
                    name: name.into(),
                    size: 1,
                    mtime: 1,
                },
                kind: PictureKind::Image,
                image: Arc::new(crate::image_frame::still(image::RgbaImage::new(8, 8))),
            }),
        }
    }

    fn held(listing: usize, name: &str) -> Held {
        Held {
            listing,
            total: 1,
            start: 0,
            rows: vec![RowFacts {
                name: name.into(),
                size: 1,
                mtime: 1,
                icon: "image-x-generic".into(),
                mode: 0o100644,
                ..Default::default()
            }],
        }
    }

    fn cached() -> Map {
        let mut map = Map {
            listing: 1,
            path: "/files".into(),
            ..Default::default()
        };
        map.remember(0, picture("a.png"));
        map.follow(&held(2, "b.png"), "/files");
        assert_eq!(map.carried.len(), 1);
        map
    }

    #[test]
    fn fx477_cached_picture_rejects_changed_facts_and_leaving_the_folder_releases_it() {
        let mut map = cached();
        let mut changed = held(3, "a.png");
        changed.rows[0].size = 2;
        map.follow(&changed, "/files");
        assert!(map.slots.is_empty() && map.carried.is_empty());
        assert_eq!(map.counters.retired, 1);
        let mut map = cached();
        map.follow(&held(3, "a.png"), "/else");
        assert!(map.slots.is_empty() && map.carried.is_empty());
        assert_eq!(map.counters.retired, 1);
    }

    #[test]
    fn fx477_cached_picture_restores_when_its_facts_arrive_and_release_drops_it() {
        let mut map = cached();
        map.restore(&held(2, "a.png"));
        assert!(matches!(map.slots.get(&0), Some(Slot::Ready { .. })));
        assert!(map.carried.is_empty());
        map.follow(&held(3, "b.png"), "/files");
        map.release();
        assert!(map.slots.is_empty() && map.carried.is_empty());
        assert_eq!(map.counters.retired, 1);
    }

    #[test]
    fn fx477_cached_pictures_share_the_record_cap_and_pixel_budget() {
        let mut map = Map {
            listing: 1,
            path: "/files".into(),
            ..Default::default()
        };
        let cap = map.slot_cap();
        for listing in 2..=cap + 6 {
            map.remember(0, picture(&format!("{listing}.png")));
            map.follow(&held(listing, "absent.png"), "/files");
            map.trim();
            assert!(map.order.len() + map.carried.len() <= cap);
        }
        assert_eq!(map.carried.len(), cap);
        let mut map = cached();
        map.remember(0, picture("b.png"));
        super::super::retain::evict(&mut map, &[0], 64);
        assert!(map.carried.is_empty());
        assert!(matches!(map.slots.get(&0), Some(Slot::Ready { .. })));
    }

    fn at(path: &str, listing: usize, name: &str) -> Map {
        let mut map = Map {
            listing,
            path: path.into(),
            drawn: Some(super::super::surface::Want {
                span: (0, 0),
                only: None,
            }),
            ..Default::default()
        };
        map.remember(0, picture(name));
        map
    }

    // Lists `path`, then draws its first row with a picture of its own.
    fn visit(map: &mut Map, path: &str, name: &str) {
        let listing = map.listing + 1;
        map.follow(&held(listing, name), path);
        map.drawn = Some(super::super::surface::Want {
            span: (0, 0),
            only: None,
        });
        if map.slots.is_empty() {
            map.remember(0, picture(name));
        }
    }

    #[test]
    fn a_left_folders_drawn_pictures_come_back_and_only_the_last_two_folders_keep_theirs() {
        let mut map = at("/a", 1, "a.png");
        let Some(Slot::Ready { picture, .. }) = map.slots.get(&0) else {
            panic!("a drawn picture");
        };
        let first = Arc::clone(picture);
        visit(&mut map, "/b", "b.png");
        assert_eq!((map.left_len(), map.counters.retired), (1, 0));
        visit(&mut map, "/a", "a.png");
        assert!(
            matches!(map.slots.get(&0), Some(Slot::Ready { picture, .. }) if Arc::ptr_eq(picture, &first)),
            "the same texture, never a second decode"
        );
        visit(&mut map, "/c", "c.png");
        visit(&mut map, "/a", "a.png");
        assert!(
            matches!(map.slots.get(&0), Some(Slot::Ready { picture, .. }) if Arc::ptr_eq(picture, &first)),
            "returning to the oldest of two cached folders takes it back before saving the one left"
        );
        assert_eq!((map.left_len(), map.counters.retired), (2, 0));
        visit(&mut map, "/d", "d.png");
        assert_eq!(
            (map.left_len(), map.counters.retired),
            (2, 1),
            "/b leaves first"
        );
        map.release();
        assert_eq!((map.left_len(), map.counters.retired), (0, 4));
    }

    #[test]
    fn a_left_picture_whose_size_or_time_changed_is_retired_on_return() {
        for change in [
            |row: &mut RowFacts| row.size += 1,
            |row: &mut RowFacts| row.mtime += 1,
        ] {
            let mut map = at("/a", 1, "a.png");
            map.follow(&held(2, "b.png"), "/b");
            let mut back = held(3, "a.png");
            change(&mut back.rows[0]);
            map.follow(&back, "/a");
            assert!(map.slots.is_empty() && map.carried.is_empty());
            assert_eq!((map.left_len(), map.counters.retired), (0, 1));
        }
    }

    #[test]
    fn left_pictures_count_in_the_cap_and_the_pixel_budget_and_go_before_the_open_folders() {
        let mut map = at("/a", 1, "a.png");
        map.follow(&held(2, "b.png"), "/b");
        let cap = map.slot_cap();
        for row in 0..cap {
            map.remember(row, picture(&format!("{row}.png")));
            assert!(map.order.len() + map.left_len() <= cap);
        }
        assert_eq!((map.order.len(), map.left_len()), (cap, 0));
        let mut map = at("/a", 1, "a.png");
        map.follow(&held(2, "b.png"), "/b");
        map.remember(0, picture("b.png"));
        assert_eq!(map.retained_pixels(), 128);
        super::super::retain::evict(&mut map, &[0], 64);
        assert_eq!((map.left_len(), map.retained_pixels()), (0, 64));
        assert!(matches!(map.slots.get(&0), Some(Slot::Ready { .. })));
    }
}
