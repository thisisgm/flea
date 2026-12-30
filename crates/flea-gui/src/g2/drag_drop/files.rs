//! The window's file client on the process drag router: which offers it claims, which drops it hands to the Shell, and when its window's lift stops being its own.
use super::router::{Client, Native, Offered};
use flea::ui_logic_drag_drop::{self as core, PLAIN, ROWS_MIME, URILIST};
use gpui::{NativeDragAction, NativeDragActions};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// A native drop this window's client accepted, owned so it can wait for the disk facts.
#[derive(Clone, Debug)]
pub struct Arrived {
    pub position: (f32, f32),
    pub marker: Option<String>,
    pub urls: Vec<String>,
    pub plain: Option<String>,
    /// The drop shelf's token and intent, which the drop redeems rather than reading the URIs.
    pub shelf: Option<String>,
    pub action: Option<NativeDragAction>,
    pub ctrl: bool,
    pub shift: bool,
}

/// A window's current lift as its file client knows it.
#[derive(Debug)]
pub(super) struct Holding {
    /// The marker's first line.
    pub(super) tag: String,
    pub(super) serial: u64,
    /// The platform got this lift only once its paths came, and neither a drop nor a new press has been seen since.
    pub(super) handed: bool,
}

pub(super) type Held = Rc<RefCell<Option<Holding>>>;

/// What another window's drag offered when it entered this window, so a folder row under it can say what a release does.
pub(super) type Hover = Rc<RefCell<Option<Arrived>>>;

// The window's file client: it claims drags carrying files, Flea's marker or plain text over this window only; text without a local path is refused with its sentence.
pub(super) struct Files {
    pub(super) window: u64,
    pub(super) send: async_channel::Sender<Arrived>,
    pub(super) held: Held,
    pub(super) hover: Hover,
    /// Told which lift serial ended in another window or app, so its own lift and cue can retire.
    pub(super) ended: Option<async_channel::Sender<u64>>,
}

// A marker begins with its lift tag on the first line.
fn marker_matches(marker: Option<&str>, tag: &str) -> bool {
    marker.is_some_and(|marker| {
        marker
            .strip_prefix(tag)
            .is_some_and(|rest| rest.starts_with('\n'))
    })
}

// A tab lift is the tab strip's alone, whatever else it offers.
fn carries_files(types: &[String]) -> bool {
    !types
        .iter()
        .any(|kind| kind == crate::tabs::transfer::TAB_MIME)
        && types.iter().any(|kind| {
            kind == URILIST
                || kind == ROWS_MIME
                || kind == PLAIN
                || kind == core::PLAIN_UTF8
                || kind == core::SHELF_MIME
        })
}

impl Client for Files {
    fn offer(&self, offered: &Offered<'_>) -> Option<NativeDragActions> {
        // Copy preferred, as DropInto accepts CopyAction; move too, so a move-only (Shift) source still negotiates, and the transfer stays this window's.
        (offered.window == self.window && carries_files(offered.types)).then_some(
            NativeDragActions {
                copy: true,
                move_: true,
                preferred: NativeDragAction::Copy,
            },
        )
    }

    fn land(&self, native: &Native<'_>) -> Option<bool> {
        if native.window != self.window || !carries_files(native.types) {
            return None;
        }
        let text = |bytes: Option<Arc<[u8]>>| {
            bytes.map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        };
        let marker = native.get(ROWS_MIME);
        let own = self.held.borrow().as_ref().is_some_and(|held| {
            let rest = marker
                .as_ref()
                .and_then(|marker| marker.strip_prefix(held.tag.as_bytes()));
            rest.is_some_and(|rest| rest.starts_with(b"\n"))
        });
        let arrived = || Arrived {
            position: native.position,
            marker: text(marker.clone()),
            urls: native
                .get(URILIST)
                .map_or(Vec::new(), |bytes| core::uri_lines(&bytes)),
            plain: text(native.get(PLAIN)).or_else(|| text(native.get(core::PLAIN_UTF8))),
            shelf: text(native.get(core::SHELF_MIME)),
            action: native.action,
            ctrl: native.ctrl,
            shift: native.shift,
        };
        if !native.dropped {
            let mut hover = self.hover.borrow_mut();
            // This window's cues read its own lift, never a copy of it.
            if own {
                *hover = None;
                return Some(true);
            }
            // Every move lands here and a wide lift's list is megabytes, so one lift's list is read once.
            let same = hover.as_mut().filter(|held| {
                let held = held.marker.as_ref().map(String::as_bytes);
                held.is_some() && held == marker.as_deref()
            });
            match same {
                Some(held) => {
                    held.position = native.position;
                    held.action = native.action;
                    (held.ctrl, held.shift) = (native.ctrl, native.shift);
                }
                None => *hover = Some(arrived()),
            }
            return Some(true);
        }
        *self.hover.borrow_mut() = None;
        // This window's current lift came back in: GPUI restores it and its pane on_drop lands it, so the native copy is not landed twice; any other lift's marker lands natively.
        if own && native.get(URILIST).is_some() {
            return Some(true);
        }
        Some(self.send.try_send(arrived()).is_ok())
    }

    // A dropped lift can no longer be taken back, and one whose native session ended is no longer this window's.
    fn source(&self, event: &gpui::NativeDragEvent) {
        let ended = matches!(
            event.phase,
            gpui::NativeDragPhase::Finished | gpui::NativeDragPhase::Cancelled
        );
        let mut held = self.held.borrow_mut();
        let matched = held
            .as_ref()
            .is_some_and(|lift| lift.serial == event.source_id);
        let ending_tag = if matched {
            if event.phase == gpui::NativeDragPhase::Dropped
                && let Some(lift) = held.as_mut()
            {
                lift.handed = false;
            }
            if ended {
                held.take().map(|lift| lift.tag)
            } else {
                None
            }
        } else {
            None
        };
        drop(held);
        if ended {
            let process_tag = format!("{}#{}", super::instance(), event.source_id);
            let mut hover = self.hover.borrow_mut();
            let same_source = hover.as_ref().is_some_and(|arrived| {
                let marker = arrived.marker.as_deref();
                marker_matches(marker, &process_tag)
                    || ending_tag
                        .as_deref()
                        .is_some_and(|tag| marker_matches(marker, tag))
            });
            if same_source {
                *hover = None;
            }
            drop(hover);
            if matched && let Some(ended) = &self.ended {
                let _ = ended.try_send(event.source_id);
            }
        }
    }
}
