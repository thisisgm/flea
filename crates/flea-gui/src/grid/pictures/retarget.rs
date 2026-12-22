//! View, zoom and scale target changes: upgrade capped slots for larger tiles and shrink or retire oversized textures.
use super::{decode, surface::Want, Map, Pictures, Slot};
use crate::grid::element::Thumbnail;
use gpui::Context;
use std::{rc::Rc, sync::Arc};

impl Pictures {
    pub(super) fn reconcile_targets<T: 'static>(
        self: &Rc<Self>,
        map: &mut Map,
        target: Option<u32>,
        cx: &mut Context<T>,
    ) {
        let Some(drawn) = map.drawn.as_ref() else {
            return;
        };
        match &drawn.only {
            Some((shown, first, end)) => {
                let rows = Rc::clone(shown);
                for &row in Want::shown_slice(&rows, *first, *end) {
                    self.reconcile_row(map, row, target, cx);
                }
            }
            None => {
                let (first, last) = drawn.span;
                for row in first..=last {
                    self.reconcile_row(map, row, target, cx);
                }
            }
        }
    }

    fn reconcile_row<T: 'static>(
        self: &Rc<Self>,
        map: &mut Map,
        row: usize,
        target: Option<u32>,
        cx: &mut Context<T>,
    ) {
        match map.slots.get_mut(&row) {
            Some(Slot::Ready {
                file,
                picture,
                capped,
                redecoding,
                ..
            }) => {
                let reload = decode::needs_upgrade(*capped, target) && !file.is_empty();
                let shrink = target.filter(|_| decode::oversized(picture.decoded(), target));
                if reload || shrink.is_some() {
                    if redecoding.as_ref().is_none_or(|run| run.target != target) {
                        let work = shrink
                            .filter(|_| !reload)
                            .map(|edge| decode::spawn_shrink(Arc::clone(&picture.image), edge, cx));
                        *redecoding = Some(self.start_decode(row, file.clone(), target, work, cx));
                    }
                } else {
                    *redecoding = None;
                }
            }
            Some(Slot::Decoding { file, request, .. }) if request.target != target => {
                *request = self.start_decode(row, file.clone(), target, None, cx);
            }
            _ => {}
        }
    }

    // An in-place upgrade or slot shrink finished: swap the picture, or forget a failed upgrade so the backend is asked again.
    pub(super) fn redecoded(
        &self,
        row: usize,
        target: Option<u32>,
        decoded: Option<decode::Decoded>,
    ) {
        enum Outcome {
            None,
            Replaced(Arc<Thumbnail>),
            Forget,
        }
        let mut map = self.map.borrow_mut();
        let outcome = match map.slots.get_mut(&row) {
            Some(Slot::Ready {
                file,
                picture,
                capped,
                redecoding,
                ..
            }) => {
                *redecoding = None;
                match decoded {
                    Some(decoded) => {
                        *capped = if file.is_empty() {
                            None
                        } else {
                            decoded.capped
                        };
                        let next = Arc::new(Thumbnail {
                            identity: picture.identity.clone(),
                            kind: picture.kind,
                            image: decoded.image,
                        });
                        Outcome::Replaced(std::mem::replace(picture, next))
                    }
                    None if decode::needs_upgrade(*capped, target) => Outcome::Forget,
                    None => Outcome::None,
                }
            }
            _ => Outcome::None,
        };
        match outcome {
            Outcome::Replaced(old) => {
                map.bases.remove(&row);
                if let Some(mut refinement) = map.refinements.remove(&row) {
                    refinement.cancel();
                }
                map.retire(&old);
                map.trim();
            }
            Outcome::Forget => {
                map.forget(row);
                map.refresh.insert(row);
                map.key = None;
            }
            Outcome::None => {}
        }
    }
}
