//! Quick Look over the window: pv1's card, built on first open, its subject read through the pane's backend.
use crate::{
    g2::quick_look_overlay::{Body, Event, QuickLook, Subject},
    state::Shell,
};
use flea::keys::Context as Keys;
use flea::{
    protocol::RowFacts,
    ui_logic_preview_core::{
        kinds::{self, State},
        rect::Shape,
    },
};
use gpui::{AppContext, Context, Entity, Subscription, Task, Window};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[path = "quick_look_compare.rs"]
mod compare_open;
#[path = "quick_look_docs.rs"]
mod docs;
#[path = "quick_look_events.rs"]
mod events;
#[path = "quick_look_interim.rs"]
mod interim;
#[path = "quick_look_keys.rs"]
mod keys;
#[path = "quick_look_mount.rs"]
mod mount;
#[path = "quick_look_readers.rs"]
pub(crate) mod readers;
#[path = "quick_look_replies.rs"]
mod replies;
#[path = "quick_look_warm.rs"]
pub(crate) mod warm;
#[path = "quick_look_wire.rs"]
pub(crate) mod wire;

// Its own token range, so a reply the column asked for never reads as one of these.
static NEXT: AtomicU64 = AtomicU64::new(1 << 40);
fn token() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

const S_IFMT: u32 = 0o170000;

pub(super) fn open_expanded(data: &flea::jsondoc::Json) -> bool {
    data.get("preview")
        .and_then(|preview| preview.get("quickLookExpanded"))
        .and_then(flea::jsondoc::Json::as_bool)
        == Some(true)
}
const S_IFREG: u32 = 0o100000;

/// What the open card still waits for from the backend.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    Nothing,
    Code {
        path: String,
    },
    Meta {
        path: String,
        link: Option<String>,
    },
    Compare {
        a: String,
        b: String,
    },
    /// Compare on rows outside the held window: the backend's snapshot of them, then its validated paths (Ops.js menuKinds).
    Resolve {
        listing: usize,
        rows: Vec<usize>,
        mark: Option<Box<RowFacts>>,
        kinds: Option<Vec<u32>>,
    },
}

pub(crate) struct Host {
    pub view: Entity<QuickLook>,
    // The view can close before the host receives its close event and restores focus.
    open: bool,
    pub side: usize,
    pub token: u64,
    pub ask: Ask,
    /// The cursor row the card was opened on, so a Follow knows where it started.
    pub row: Option<usize>,
    /// Compare's backend answer and patch, "" until it lands.
    pub answer: String,
    pub patch: String,
    pub prior: Keys,
    /// The mounted view's outbox and the token of its meta ask, 0 once answered.
    pub wire: wire::Wire,
    pub meta: u64,
    /// The decoder media plays through; None uses the sandboxed helper.
    pub backend: Option<std::rc::Rc<dyn crate::g2::media_preview::engine::Backend>>,
    /// Preview.qml markdownSource lasts until the card closes, including moves through other kinds.
    markdown_view: crate::g2::doc_preview::markdown::View,
    /// The previewer plugin ask for the shown subject; once the card exists, a newer subject or a close drops it.
    previewer: Option<Task<()>>,
    follow: keys::Follow,
    _events: Subscription,
    _drain: Task<()>,
}

impl Host {
    #[cfg(test)]
    pub(in crate::window) fn previewer_stored(&self) -> bool {
        self.previewer.is_some()
    }
}

impl Shell {
    pub(crate) fn quick_look_open(&self, cx: &gpui::App) -> bool {
        self.quick_look
            .as_ref()
            .is_some_and(|host| cx.read_entity(&host.view, |view, _| view.is_open()))
    }

    /// Builds the card on the first open; later opens reuse it.
    pub(super) fn quick_look_host(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> &mut Host {
        if self.quick_look.is_none() {
            let catalog = self.locale.catalog.clone();
            let view = cx.new(|_| QuickLook::new(catalog));
            let events = cx.subscribe_in(&view, window, |shell, _, event: &Event, window, cx| {
                shell.quick_look_event(*event, window, cx)
            });
            // A mounted view asks as it lays out and scrolls; each ask wakes this drain, which sends it.
            let (wire, woken) = wire::Wire::new();
            let drain = cx.spawn(async move |this, cx| {
                while woken.recv().await.is_ok() {
                    if this
                        .update(cx, |shell, _| shell.quick_look_drain())
                        .is_err()
                    {
                        break;
                    }
                }
            });
            self.quick_look = Some(Host {
                view,
                open: false,
                side,
                token: 0,
                ask: Ask::Nothing,
                row: None,
                answer: String::new(),
                patch: String::new(),
                prior: Keys::Listing,
                wire,
                meta: 0,
                backend: None,
                markdown_view: Default::default(),
                previewer: None,
                follow: Default::default(),
                _events: events,
                _drain: drain,
            });
        }
        self.restyle_quick_look(window, cx);
        self.quick_look_release();
        let data = &self.launch.settings.data;
        let host = self.quick_look.as_mut().expect("built above");
        docs::remember_markdown(host, cx);
        host.view
            .update(cx, |view, cx| view.apply_preview_settings(data, cx));
        host.side = side;
        host
    }

    /// Handles Space on a cursor file or refuses a cursor hidden by the filter.
    pub(crate) fn open_quick_look(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = self.panes[side]
            .as_ref()
            .filter(|p| !p.pane.busy() && !p.stopped)
        else {
            return false;
        };
        let index = pane.pane.cursor;
        if !pane.row_shown(index) {
            let text = self.locale.catalog.tr("filter.row_hidden");
            self.fileops_say(side, &text, false, cx);
            return true;
        }
        let Some(row) = pane
            .pane
            .held
            .row(index)
            .filter(|row| !row.dir && !row.name.is_empty())
            .cloned()
        else {
            return false;
        };
        let path = crate::navigation::history::join(pane.pane.path(), &row.name);
        self.show_row(side, index, &row, path, window, cx);
        true
    }

    /// One row's subject by its kind, held back until the backend answers what it still needs.
    pub(super) fn show_row(
        &mut self,
        side: usize,
        index: usize,
        row: &RowFacts,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = kinds::quick_look_kind(&row.icon, &row.name, false);
        let subject = |state, body| Subject {
            name: row.name.clone(),
            hidden: crate::row::is_hidden_row(row),
            icon: row.icon.clone(),
            mode: row.mode,
            state,
            shape: Shape::unknown(state),
            body,
        };
        // A name with no known type opens by its head (.bash_aliases, .jc141rc): as text, or as code after #!.
        let sniff =
            crate::window::sniff::lookup(row, &path).filter(|_| state == State::Unsupported);
        let text = sniff.as_ref().and_then(|(_, head)| *head);
        let empty_text = state == State::Unsupported
            && row.kind == kinds::UNKNOWN_KIND
            && row.size == 0
            && row.mode & S_IFMT == S_IFREG
            && row.link.is_none();
        let mount = mount::Mount::of(row)
            .or_else(|| empty_text.then_some(mount::Mount::Text))
            .or_else(|| text?.pick(mount::Mount::Text, mount::Mount::Code));
        if let Some(mount) = mount
            && self.show_doc(side, Some(index), row, &path, mount, window, cx)
        {
            return;
        }
        if state == State::Image {
            self.show_picture(side, index, row, path, window, cx);
            return;
        }
        let token = token();
        let host = self.quick_look_host(side, window, cx);
        host.token = token;
        host.row = Some(index);
        host.previewer = None;
        let (subject, revealed, line, ask) = match state {
            State::Text => {
                let state = if kinds::is_code(&row.name) {
                    State::Code
                } else {
                    State::Text
                };
                let body = Body::Text {
                    lines: Vec::new(),
                    count: String::new(),
                };
                let line = wire::code_line(token, &path, 1);
                (subject(state, body), false, Some(line), Ask::Code { path })
            }
            _ => {
                let pending = matches!(sniff, Some((_, None)))
                    || self.quick_look_previewer(row, &path, token, window, cx);
                let body = if pending {
                    Body::Pending
                } else {
                    self.quick_look_refusal()
                };
                (
                    subject(State::Unsupported, body),
                    !pending,
                    None,
                    Ask::Nothing,
                )
            }
        };
        let early = replies::header_path(&ask, &subject.body);
        let host = self.quick_look_host(side, window, cx);
        host.ask = ask;
        self.show(subject, revealed, line, window, cx);
        self.quick_look_header(token, early, cx);
        // Unread yet, the card opens as it is and reopens by its head once read.
        if let Some((key, None)) = sniff {
            self.quick_look_sniff(key, token, (side, index), row.clone(), window, cx);
        }
    }

    /// Opens or replaces the card's subject and sends its one ask; the card takes the keyboard.
    fn show(
        &mut self,
        subject: Subject,
        revealed: bool,
        line: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start_expanded = open_expanded(&self.launch.settings.data);
        let Some(host) = self.quick_look.as_mut() else {
            return;
        };
        let opening = !host.view.read(cx).is_open();
        if opening {
            self.user_keys.goto.cancel();
            host.follow = Default::default();
            host.prior = self.keyboard.context;
            for pane in self.panes.iter_mut().flatten() {
                pane.cancel_pending_input();
            }
        }
        let side = host.side;
        let row = host
            .row
            .and_then(|i| self.panes[side].as_ref()?.pane.held.row(i));
        let context = keys::context(&subject);
        host.view.update(cx, |view, cx| {
            if opening {
                view.expanded = start_expanded;
            }
            view.set_info_facts(row.filter(|row| row.name == subject.name).map(Into::into));
            view.open(subject, revealed, cx);
        });
        host.open = true;
        self.keyboard.context = context;
        self.keyboard.disarm();
        window.focus(&self.focus, cx);
        if let Some(line) = line {
            self.quick_look_send(side, line);
        }
        cx.notify();
    }

    /// A Compare snapshot still resolving is closed on its own side before its ask is replaced or the card closes.
    fn quick_look_release(&mut self) {
        let Some(host) = self.quick_look.as_mut().filter(|h| h.token != 0) else {
            return;
        };
        if matches!(host.ask, Ask::Resolve { .. }) {
            let (side, token) = (host.side, host.token);
            host.token = 0;
            host.ask = Ask::Nothing;
            self.quick_look_send(side, compare_open::close_line(token));
        }
    }

    fn quick_look_send(&mut self, side: usize, line: String) {
        let locale = self.locale.clone();
        let Some(pane) = self.panes[side].as_mut().filter(|p| !p.stopped) else {
            return;
        };
        if let Some(backend) = pane.backend.as_ref()
            && let Err(error) = backend.line(line)
        {
            pane.stopped = true;
            pane.record_error(error, &locale);
        }
    }

    fn quick_look_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_look_drain();
        self.quick_look_release();
        let Some(host) = self.quick_look.as_mut().filter(|host| host.open) else {
            return;
        };
        host.open = false;
        host.follow = Default::default();
        host.markdown_view = Default::default();
        host.previewer = None;
        host.meta = 0;
        host.token = 0;
        host.ask = Ask::Nothing;
        host.row = None;
        host.answer.clear();
        host.patch.clear();
        let (prior, side) = (host.prior, host.side);
        // A card opened from the focused column hands the keyboard back to it.
        let column = matches!(prior, Keys::Preview | Keys::Pdf | Keys::Media)
            .then(|| self.selection_preview(side))
            .flatten();
        match column {
            Some(ref column) => window.focus(&column.read(cx).focus.clone(), cx),
            None => window.focus(&self.focus, cx),
        }
        self.keyboard.context = if column.is_some() {
            prior
        } else {
            Keys::Listing
        };
        self.keyboard.disarm();
        cx.notify();
    }
}
