//! View and scale target changes: upgrade capped slots for Grid/HiDPI and shrink or retire oversized List textures.
use super::{decode, surface::Want, Map, Pictures, Redecode, Slot};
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
        let listing = map.listing;
        match &drawn.only {
            Some((shown, first, end)) => {
                let rows = Rc::clone(shown);
                for &row in Want::shown_slice(&rows, *first, *end) {
                    self.reconcile_row(map, listing, row, target, cx);
                }
            }
            None => {
                let (first, last) = drawn.span;
                for row in first..=last {
                    self.reconcile_row(map, listing, row, target, cx);
                }
            }
        }
    }

    fn reconcile_row<T: 'static>(
        self: &Rc<Self>,
        map: &mut Map,
        listing: usize,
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
                if decode::needs_upgrade(*capped, target) && !file.is_empty() {
                    if redecoding.as_ref().is_none_or(|run| run.target != target) {
                        let answered = file.to_owned();
                        let pictures = Rc::downgrade(self);
                        let task = cx.spawn(async move |this, cx| {
                            let decoded = decode::load_file(&answered, target, cx).await;
                            let _ = this.update(cx, |_, cx| {
                                if let Some(pictures) = pictures.upgrade() {
                                    pictures.present(cx, move |pictures| {
                                        pictures
                                            .redecoded(listing, row, &answered, target, decoded);
                                    });
                                }
                            });
                        });
                        *redecoding = Some(Redecode {
                            target,
                            _task: task,
                        });
                    }
                } else if let Some(edge) =
                    target.filter(|_| decode::oversized(picture.decoded(), target))
                {
                    if redecoding
                        .as_ref()
                        .is_none_or(|run| run.target != Some(edge))
                    {
                        let work = decode::spawn_shrink(Arc::clone(&picture.image), edge, cx);
                        let answered = file.to_owned();
                        let pictures = Rc::downgrade(self);
                        let task = cx.spawn(async move |this, cx| {
                            let decoded = work.await;
                            let _ = this.update(cx, |_, cx| {
                                if let Some(pictures) = pictures.upgrade() {
                                    pictures.present(cx, move |pictures| {
                                        pictures.redecoded(
                                            listing,
                                            row,
                                            &answered,
                                            Some(edge),
                                            decoded,
                                        );
                                    });
                                }
                            });
                        });
                        *redecoding = Some(Redecode {
                            target: Some(edge),
                            _task: task,
                        });
                    }
                } else if redecoding.is_some() {
                    *redecoding = None;
                }
            }
            Some(Slot::Decoding {
                file,
                target: decoding_target,
                _task,
                ..
            }) if *decoding_target != target => {
                let answered = file.to_owned();
                let pictures = Rc::downgrade(self);
                *_task = cx.spawn(async move |this, cx| {
                    let decoded = decode::load_file(&answered, target, cx).await;
                    let _ = this.update(cx, |_, cx| {
                        if let Some(pictures) = pictures.upgrade() {
                            pictures.present(cx, move |pictures| {
                                pictures.decoded(listing, row, &answered, target, decoded);
                            });
                        }
                    });
                });
                *decoding_target = target;
            }
            _ => {}
        }
    }

    // An in-place upgrade or slot shrink finished: swap the picture, or forget a failed upgrade so the backend is asked again.
    fn redecoded(
        &self,
        listing: usize,
        row: usize,
        file: &str,
        target: Option<u32>,
        decoded: Option<decode::Decoded>,
    ) {
        enum Outcome {
            None,
            Replaced(Arc<Thumbnail>),
            Forget,
        }
        let mut map = self.map.borrow_mut();
        if map.listing != listing {
            return;
        }
        let outcome = match map.slots.get_mut(&row) {
            Some(Slot::Ready {
                file: slot_file,
                picture,
                capped,
                redecoding,
                ..
            }) if slot_file == file
                && redecoding.as_ref().is_some_and(|run| run.target == target) =>
            {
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
