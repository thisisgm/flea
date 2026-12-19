//! Retained card geometry, scrolling and row hit testing.
use super::{rows, Built, Entry, Rect};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_CARD_ID: AtomicU64 = AtomicU64::new(1);

impl super::Menu {
    /// Moves the keyboard cursor to a live row of the open card, as an answer that lands under the menu may ask.
    pub fn land(&mut self, index: usize) {
        if let Some(card) = &mut self.card
            && card.entries.get(index).is_some_and(Entry::steppable)
        {
            card.cursor = Some(index);
            card.settle_cursor(self.last_pointer);
        }
    }

    /// Keep the target name visible beside or below a card that flips upward.
    pub(in crate::g2::context_menus) fn avoid_target(&mut self, target: Rect, inset: f32) {
        let Some(card) = &mut self.card else { return };
        let frame = &mut card.frame;
        if frame.y >= target.y + target.h || frame.y + frame.h <= target.y {
            return;
        }
        let right = target.x + target.w;
        if right + frame.w <= self.work.x + self.work.w {
            frame.x = right;
        } else if target.x - frame.w >= self.work.x {
            frame.x = target.x - frame.w;
        } else if target.y - frame.h >= self.work.y + inset {
            frame.y = target.y - frame.h;
        } else {
            // Neither side fits the whole name. Leave as much of its start as possible.
            frame.x = self.work.x + self.work.w - frame.w;
        }
        self.at = (frame.x, frame.y);
        card.seed_pointer(self.last_pointer);
    }
}

pub struct Card {
    pub(in crate::g2::context_menus) access_id: u64,
    pub entries: Vec<Entry>,
    pub built: Built,
    pub frame: Rect,
    pub content_y: i32,
    pub view_h: i32,
    // The view the work area allows before a half-row trim.
    pub(super) full_h: i32,
    pub cursor: Option<usize>,
    pub(super) pointer_row: Option<usize>,
    // The wheel's and the touchpad's leftover travel, one each per card, as each v0.3.12 CardScroll keeps its own.
    pub(super) notch: i32,
    pub(super) touch: f32,
    // The busy row's Omi, kept across a refresh so its crawl does not restart.
    pub busy: std::rc::Rc<crate::feedback::spinner::Crawl>,
}

impl Card {
    pub(super) fn new(
        entries: Vec<Entry>,
        built: Built,
        frame: Rect,
        cursor: Option<usize>,
    ) -> Self {
        let full_h = frame.h as i32 - 2 * built.metrics.pad;
        let mut card = Self {
            access_id: NEXT_CARD_ID.fetch_add(1, Ordering::Relaxed),
            entries,
            built,
            view_h: full_h,
            full_h,
            frame,
            content_y: 0,
            cursor,
            pointer_row: None,
            notch: 0,
            touch: 0.,
            busy: Default::default(),
        };
        card.settle();
        card
    }

    pub(super) fn first(entries: &[Entry]) -> Option<usize> {
        usize::try_from(rows::step_row(entries, -1, 1)).ok()
    }

    pub(super) fn restore_cursor(&mut self, index: usize, pointer: Option<(f32, f32)>) {
        if self.entries.get(index).is_some_and(Entry::steppable) {
            self.cursor = Some(index);
            self.settle();
            self.seed_pointer(pointer);
        }
    }

    // The scroll a cursor move lands on, and the view trimmed so a clipped edge cuts a row at half.
    pub(super) fn settle(&mut self) {
        let full = self.full_h;
        let (y, h) = match self.cursor {
            Some(cursor) => {
                self.built
                    .metrics
                    .scroll_for(&self.entries, cursor, self.content_y, full)
            }
            None => self
                .built
                .metrics
                .menu_cut(&self.entries, self.content_y, full, None),
        };
        self.content_y = y;
        self.view_h = h;
        self.frame.h = (h + 2 * self.built.metrics.pad) as f32;
    }

    // A scroll or trim can change the row under a stationary pointer.
    pub(super) fn settle_cursor(&mut self, pointer: Option<(f32, f32)>) {
        let before = (self.content_y, self.view_h);
        self.settle();
        if (self.content_y, self.view_h) != before {
            self.seed_pointer(pointer);
        }
    }

    pub(super) fn step(&mut self, delta: isize, pointer: Option<(f32, f32)>) {
        let from = self.cursor.map_or(
            if delta > 0 {
                -1
            } else {
                self.entries.len() as isize
            },
            |at| at as isize,
        );
        if let Ok(at) = usize::try_from(rows::step_row(&self.entries, from, delta))
            && at < self.entries.len()
        {
            self.cursor = Some(at);
        }
        self.settle_cursor(pointer);
    }

    pub fn row_screen_top(&self, index: usize) -> f32 {
        self.frame.y
            + (self.built.metrics.pad + self.built.metrics.row_top(&self.entries, index)
                - self.content_y) as f32
    }

    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let f = self.frame;
        if x < f.x
            || x >= f.x + f.w
            || y < f.y + self.built.metrics.pad as f32
            || y >= f.y + (self.built.metrics.pad + self.view_h) as f32
        {
            return None;
        }
        let content = (y - f.y) as i32 - self.built.metrics.pad + self.content_y;
        let mut top = 0;
        for (index, entry) in self.entries.iter().enumerate() {
            top += self.built.metrics.height(entry);
            if content < top {
                return entry.steppable().then_some(index);
            }
        }
        None
    }

    pub(super) fn seed_pointer(&mut self, pointer: Option<(f32, f32)>) {
        self.pointer_row = pointer.and_then(|(x, y)| self.row_at(x, y));
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        let f = self.frame;
        x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h
    }
}
