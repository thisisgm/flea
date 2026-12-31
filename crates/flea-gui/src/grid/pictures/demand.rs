//! One thumbnail demand owner for browser panes and the picker, with shared cancellation and background decode.
use super::{
    decode, is_image, surface::Want, Key, Pictures, Policy, Slot, FIRST_SETTLE_MS, SETTLE_MS,
};
use crate::{
    grid::element::{Identity, PictureKind, Thumbnail},
    list::pane::Held,
};
use gpui::{Context, Window};
use std::{rc::Rc, sync::Arc, time::Duration};

pub(crate) struct Demand<'a> {
    pub held: &'a Rc<Held>,
    pub path: &'a str,
    pub live: bool,
    pub busy: bool,
    pub want: Option<Want>,
    pub policy: Policy,
    pub target: Option<u32>,
    pub list: bool,
}

// One request line naming rows, the way Backend.qml writes thumb and thumbcancel: {"c":"thumb","rows":[4,5],"cacheOnly":false}.
fn rows_line(command: &str, rows: &[usize], cache: Option<bool>, refresh: bool) -> String {
    let rows: Vec<String> = rows.iter().map(usize::to_string).collect();
    let cache = cache.map_or(String::new(), |cache| format!(",\"cacheOnly\":{cache}"));
    let refresh = if refresh { ",\"refresh\":true" } else { "" };
    format!(
        "{{\"c\":\"{command}\",\"rows\":[{}]{cache}{refresh}}}",
        rows.join(",")
    )
}

fn same_view(old: Key, new: Key) -> bool {
    Key {
        cache: new.cache,
        ..old
    } == new
}

impl Pictures {
    /// Every frame: the shown surface follows its listing and settles its asks; a surface not live lets every picture go.
    pub(crate) fn sync<T: 'static>(
        self: &Rc<Self>,
        input: Demand<'_>,
        window: &mut Window,
        cx: &mut Context<T>,
        settle: impl FnOnce(&mut T, Key, &mut Context<T>) + 'static,
    ) -> Vec<String> {
        let Demand {
            held,
            path,
            live,
            busy,
            want,
            policy,
            target,
            list,
        } = input;
        self.attach(window, cx);
        let mut map = self.map.borrow_mut();
        map.policy = Some(policy);
        let mut lines = Vec::new();
        if !live {
            let pending = map.release();
            if !pending.is_empty() && map.listing == held.listing {
                map.counters.cancelled += pending.len();
                lines.push(rows_line("thumbcancel", &pending, None, false));
            }
        } else if !busy {
            let target_changed = map.target != target || map.list != list;
            map.target = target;
            map.list = list;
            if map.listing != held.listing {
                map.follow(held, path);
            }
            let window_now = Rc::downgrade(held);
            if !map.seen.ptr_eq(&window_now) {
                // Re-plan newly held facts as well as changed rows; the viewport can stay still while its sparse window fills.
                map.key = None;
                map.restore(held);
                map.discard_stale(held);
                map.seen = window_now;
            }
            let cache = map.class_for(path).map(|class| policy.cache_only(class));
            let key = want.as_ref().map(|want| Key {
                listing: held.listing,
                span: want.span,
                only: want.only.as_ref().map(|(rows, first, end)| {
                    (Rc::as_ptr(rows).cast::<usize>() as usize, *first, *end)
                }),
                mode: policy.mode,
                cache,
            });
            if key != map.key {
                let same_view = map
                    .key
                    .zip(key)
                    .is_some_and(|(old, new)| same_view(old, new));
                if map.key.is_some_and(|old| old.cache != Some(false))
                    && key.is_some_and(|new| new.cache == Some(false))
                {
                    let misses: Vec<usize> = map
                        .order
                        .iter()
                        .copied()
                        .filter(|row| matches!(map.slots.get(row), Some(Slot::Missed { .. })))
                        .collect();
                    for row in misses {
                        map.forget(row);
                    }
                }
                map.drawn = want;
                let decoding: Vec<_> = map
                    .order
                    .iter()
                    .copied()
                    .filter(|row| {
                        !map.drawn.as_ref().is_some_and(|want| want.contains(*row))
                            && matches!(map.slots.get(row), Some(Slot::Decoding { .. }))
                    })
                    .collect();
                for row in decoding {
                    map.forget(row);
                }
                let super::Map {
                    slots,
                    drawn,
                    refresh,
                    ..
                } = &mut *map;
                refresh.retain(|row| drawn.as_ref().is_some_and(|want| want.contains(*row)));
                for (&row, slot) in slots {
                    if !drawn.as_ref().is_some_and(|want| want.contains(row))
                        && let Slot::Ready { redecoding, .. } = slot
                    {
                        *redecoding = None;
                    }
                }
                map.key = key;
                // The filesystem answer can change the plan without moving the viewport or restarting its timer.
                if !same_view {
                    map.settle = None;
                }
                if let Some(key) = key.filter(|_| map.settle.is_none()) {
                    let delay = if same_view {
                        0
                    } else if map.settled {
                        SETTLE_MS
                    } else if map.first_frame_presented {
                        0
                    } else {
                        FIRST_SETTLE_MS
                    };
                    map.settle = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(delay))
                            .await;
                        let _ = this.update(cx, |owner, cx| settle(owner, key, cx));
                    }));
                }
            }
            if target_changed && let Some(edge) = target {
                map.retire_oversized(edge);
                if list {
                    map.bases.clear();
                }
            }
            self.reconcile_targets(&mut map, target, cx);
            map.trim();
        }
        drop(map);
        self.flush_retired(window, cx);
        lines
    }

    pub(crate) fn flush_retired<T: 'static>(&self, window: &mut Window, cx: &mut Context<T>) {
        let retired = std::mem::take(&mut self.map.borrow_mut().retired);
        if retired.is_empty() {
            return;
        }
        for image in retired {
            cx.drop_image(image, Some(window));
        }
        crate::heap_trim::give_back_when_quiet(cx);
    }

    /// The pane is going: every texture leaves the atlas, which drops none of them with the map.
    pub(crate) fn release<T: 'static>(&self, window: &mut Window, cx: &mut Context<T>) {
        {
            let mut map = self.map.borrow_mut();
            map.release();
        }
        self.flush_retired(window, cx);
    }

    pub(crate) fn class(&self, path: &str, class: &str) {
        self.map.borrow_mut().set_class(path, class);
    }

    pub(crate) fn pending_class(&self, path: &str, class: &str) {
        self.map.borrow_mut().pending_class = Some((path.into(), class.into()));
    }

    // The settle fired: Thumbs.plan over the visible rows, cancelling what left them and asking what never was.
    pub(crate) fn ask(&self, held: &Held, busy: bool, key: Key, want: Option<Want>) -> Vec<String> {
        let mut map = self.map.borrow_mut();
        let Some(key) = map.key.filter(|current| same_view(key, *current)) else {
            return Vec::new();
        };
        if held.listing != key.listing || busy {
            return Vec::new();
        }
        map.settle = None;
        let Some(policy) = map.policy else {
            return Vec::new();
        };
        // Local cache reads can run before the class is known. Decoder generation still needs fsinfo.
        let cache = key.cache.unwrap_or(true);
        let ask_class =
            key.cache.is_none() && key.mode != super::Mode::Off && map.asked_fs != key.listing;
        if ask_class {
            map.asked_fs = key.listing;
        }
        // The settle's fresh viewport owns its requests and their answer admission; the frame that armed it may be older.
        map.drawn = want;
        let wanted = map.drawn.as_ref().map_or_else(Vec::new, |want| want.rows());
        // A row whose facts changed under its record is forgotten, so it is asked again for what it is now.
        let changed: Vec<usize> = map
            .order
            .iter()
            .copied()
            .filter(|&row| map.stale(held, row))
            .collect();
        let allowed = |row: usize| held.row(row).is_some_and(|facts| policy.allowed(facts));
        let gone: Vec<usize> = map
            .pending()
            .filter(|row| !wanted.contains(row) || !allowed(*row) || changed.contains(row))
            .collect();
        for &row in changed.iter().chain(&gone) {
            map.forget(row);
        }
        let ask: Vec<usize> = wanted
            .iter()
            .copied()
            .filter(|row| !map.slots.contains_key(row) && allowed(*row))
            .collect();
        for &row in &ask {
            let Some(facts) = held.row(row) else {
                continue;
            };
            let directory = map.path.clone();
            super::quality::begin_trace(&mut map, row, &directory, &facts.name);
            let slot = Slot::Asked {
                identity: Identity::of(facts),
                image: is_image(facts),
                cache,
            };
            map.remember(row, slot);
        }
        let (refresh_ask, normal_ask): (Vec<usize>, Vec<usize>) = ask
            .into_iter()
            .partition(|row| map.refresh.remove(row) && !cache);
        map.refresh.retain(|row| wanted.contains(row));
        map.counters.cancelled += gone.len();
        map.counters.asked += normal_ask.len() + refresh_ask.len();
        map.settled |= !normal_ask.is_empty()
            || !refresh_ask.is_empty()
            || (map.first_frame_presented && !ask_class);
        drop(map);
        let mut lines = Vec::new();
        if !gone.is_empty() {
            lines.push(rows_line("thumbcancel", &gone, None, false));
        }
        if !normal_ask.is_empty() {
            lines.push(rows_line("thumb", &normal_ask, Some(cache), false));
        }
        if !refresh_ask.is_empty() {
            lines.push(rows_line("thumb", &refresh_ask, Some(false), true));
        }
        if ask_class {
            lines.push(r#"{"c":"fsinfo"}"#.into());
        }
        lines
    }

    // PaneWire.onThumbed and ExtThumbs.thumbReply: an answer counts only for a row still asked in the listing it was asked in.
    pub(crate) fn thumbed<T: 'static>(
        self: &Rc<Self>,
        listing: usize,
        path: &str,
        row: usize,
        file: &str,
        cx: &mut Context<T>,
    ) {
        let mut map = self.map.borrow_mut();
        // While a new listing is in flight the held rows are still the ones asked, so the answer counts until it lands.
        if map.listing != listing {
            return;
        }
        // An answer for a row the viewport has left is not decoded; the row returns to unasked so its return asks again.
        if !map.drawn.as_ref().is_some_and(|want| want.contains(row)) {
            if matches!(map.slots.get(&row), Some(Slot::Asked { .. })) {
                map.forget(row);
            }
            return;
        }
        let Some(Slot::Asked {
            identity,
            image,
            cache,
        }) = map.slots.get(&row)
        else {
            return;
        };
        let (identity, image, cache) = (identity.clone(), *image, *cache);
        map.counters.answered += 1;
        if file.is_empty() {
            let cache_now = map
                .class_for(path)
                .zip(map.policy)
                .map(|(class, policy)| policy.cache_only(class));
            if cache && cache_now == Some(false) {
                // A lost prefetch on a class that now generates is visible work again: it returns to unasked and the settle re-plans it.
                map.forget(row);
                map.key = None;
            } else {
                let slot = if cache {
                    Slot::Missed { observed: identity }
                } else {
                    Slot::Refused { observed: identity }
                };
                map.counters.refused += usize::from(!cache);
                map.remember(row, slot);
            }
            return;
        }
        let slot = Slot::Decoding {
            identity,
            image,
            file: file.to_owned(),
            request: self.start_decode(row, file.to_owned(), map.target, None, cx),
        };
        map.remember(row, slot);
    }

    pub(super) fn decoded(
        &self,
        row: usize,
        file: String,
        identity: Identity,
        image: bool,
        decoded: Option<decode::Decoded>,
    ) {
        let mut map = self.map.borrow_mut();
        let slot = match decoded {
            Some(decoded) => {
                map.counters.decoded += 1;
                Slot::Ready {
                    file,
                    picture: Arc::new(Thumbnail {
                        identity,
                        kind: PictureKind::Image,
                        image: decoded.image,
                    }),
                    image,
                    capped: decoded.capped,
                    redecoding: None,
                }
            }
            None => {
                map.counters.refused += 1;
                Slot::Failed { identity, file }
            }
        };
        map.remember(row, slot);
    }
}

impl super::Map {
    pub(super) fn discard_stale(&mut self, held: &Held) {
        let stale: Vec<_> = self
            .order
            .iter()
            .copied()
            .filter(|&row| {
                matches!(
                    self.slots.get(&row),
                    Some(Slot::Decoding { .. } | Slot::Ready { .. })
                ) && self.stale(held, row)
            })
            .collect();
        for row in stale {
            self.forget(row);
        }
    }
}
