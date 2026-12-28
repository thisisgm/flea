//! Quick Look's keys: the context the open card takes, and each action it runs (PreviewKeys.act).
use super::{Body, Subject};
use crate::{
    state::Shell,
    window::{
        dispatch::Order,
        input::{run::held_blocked, ActionEvent},
    },
};
use flea::{
    i18n::I18n,
    jsondoc::Json,
    keys::Context as Keys,
    ui_logic_preview_core::{keys::Command, kinds::State, meta::Meta},
};
use gpui::{Context, KeyDownEvent, Task, Window};
use std::time::{Duration, Instant};

const BURST_INTERVAL: Duration = Duration::from_millis(90);
const BURST_SETTLE: Duration = Duration::from_millis(65);

#[derive(Default)]
pub(super) struct Follow {
    pub(super) last: Option<(Instant, i32)>,
    pending: Option<Task<()>>,
}

/// Focus.js lookup: the open card's kind picks the pdf, media or preview context.
pub(super) fn context(subject: &Subject) -> Keys {
    match subject.state {
        State::Pdf => Keys::Pdf,
        State::Video | State::Audio => Keys::Media,
        _ => Keys::Preview,
    }
}

// Sample input: {"t":"code","token":7,"slot":"quicklook","state":"styled","first":1,"total":2,"lines":[[5,"fn",0," main"],[]]} A code reply's lines as plain text, each line's runs joined without their roles.
pub(super) fn plain_lines(doc: &Json) -> impl Iterator<Item = String> + '_ {
    doc.get("lines")
        .and_then(Json::as_array)
        .unwrap_or(&[])
        .iter()
        .map(|runs| {
            runs.as_array()
                .unwrap_or(&[])
                .iter()
                .filter_map(Json::as_str)
                .collect()
        })
}

/// The picture body a meta reply names: a RAW's embedded picture, a link's target, or the image itself upright.
pub(super) fn picture(meta: &Meta, path: String, link: Option<&str>, catalog: &I18n) -> Body {
    if let Some(raw) = meta.raw.as_ref().filter(|raw| raw.w > 0 && raw.h > 0) {
        let (w, h) = upright(raw.w, raw.h, raw.orient);
        let caption = catalog.tr_args(
            "preview.embedded",
            &[&raw.w.to_string(), &raw.h.to_string()],
        );
        return Body::Raw {
            path: flea::bytename::exact(&raw.file),
            w,
            h,
            caption,
        };
    }
    if meta.w == 0 || meta.h == 0 {
        return Body::cannot_show(catalog, State::Image, false, true, Vec::new())
            .expect("a failed read has a sentence");
    }
    let (w, h) = upright(meta.w, meta.h, meta.orient);
    match link {
        Some(target) => Body::Link {
            path: path.into(),
            w,
            h,
            target: catalog.tr_args("preview.link_target", &[target]),
        },
        None => Body::Image {
            path: path.into(),
            w,
            h,
        },
    }
}

// EXIF orientations 5 to 8 turn the picture a quarter, so its upright width is the stored height.
pub(super) fn upright(w: u32, h: u32, orient: u32) -> (f64, f64) {
    if orient >= 5 {
        (h.into(), w.into())
    } else {
        (w.into(), h.into())
    }
}

impl Shell {
    /// Every key stays in Quick Look, including unbound window and tab keys, as v0.3.12 keeps them (EY-438).
    pub(crate) fn quick_look_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.quick_look_open(cx) {
            return false;
        }
        let stroke = &event.keystroke;
        let held = stroke.modifiers;
        if stroke.key == "end" && !held.shift && !held.alt && !held.platform {
            let code = self.quick_look.as_ref().and_then(|host| {
                let doc = host.view.read(cx).subject()?.body.doc()?;
                match &doc.view {
                    crate::g2::quick_look_overlay::doc::View::Code(code) => Some(code.clone()),
                    _ => None,
                }
            });
            if code.is_some() {
                self.quick_look_action(&ActionEvent::bare("cursorLast", Keys::Preview), window, cx);
                self.keyboard.disarm();
                return true;
            }
        }
        let Some(pane) = self.panes[self.focus_side].as_ref() else {
            return true;
        };
        let seat = flea::keys::sequence::Seat {
            listing: pane.pane.held.listing as u64,
            cursor: pane.pane.cursor,
            view: self.view as u64,
            focus: self.focus_side as u64,
            ..Default::default()
        };
        let name = self
            .launch
            .settings
            .data
            .get("keys")
            .and_then(Json::as_str)
            .unwrap_or("default");
        let held = window.modifiers();
        let mirrored = window.layout_mirrored();
        let pair_armed = self.keyboard.pair_armed(name, seat);
        let resolved = self.keyboard.resolve(name, event, held, mirrored, seat);
        if let crate::window::input::Dispatch::Action(action) = resolved
            && !(event.is_held && held_blocked(action))
        {
            let context = self.keyboard.context;
            let action = match (context, action, stroke.key.as_str()) {
                (Keys::Preview, "seekBack", "left") => "lookPrevious",
                (Keys::Preview, "seekForward", "right") => "lookNext",
                _ => action,
            };
            let event = ActionEvent {
                action,
                context,
                seat,
                pair_armed,
            };
            self.quick_look_action(&event, window, cx);
        }
        true
    }

    /// PreviewKeys.act on the open card; false while no card is open.
    pub(crate) fn quick_look_action(
        &mut self,
        event: &ActionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(view) = self
            .quick_look
            .as_ref()
            .map(|host| host.view.clone())
            .filter(|v| v.read(cx).is_open())
        else {
            return false;
        };
        let command = view.update(cx, |view, cx| view.action(event.action, cx));
        self.quick_look_drain();
        // Preview.qml toggleWrap: ui.json keeps the choice for the next card (EY-570).
        let wrapped = (event.action == "toggleWrap")
            .then(|| view.read(cx).subject()?.body.doc()?.wrap(cx))
            .flatten();
        if let Some(wrap) = wrapped {
            let leaf = Json::Obj(vec![("wrap".into(), Json::Bool(wrap))]);
            let patch = Json::Obj(vec![("preview".into(), leaf)]);
            self.change_settings(patch, window, cx);
        }
        match command {
            Command::Close => self.quick_look_closed(window, cx),
            // PreviewKeys.act cursorDown: the cursor moves under the card and the card follows a file row.
            Command::Follow(step) => {
                let side = self
                    .quick_look
                    .as_ref()
                    .map_or(self.focus_side, |host| host.side);
                self.quick_look_follow(side, step, window, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    /// QuickLook::close on an accepted tab change: the card closes and the keyboard goes back to the listing.
    pub(crate) fn quick_look_tab_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.quick_look.as_ref().map(|host| host.view.clone()) else {
            return;
        };
        view.update(cx, |view, cx| view.close(cx));
        self.quick_look_closed(window, cx);
    }

    fn quick_look_follow(
        &mut self,
        side: usize,
        step: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.panes[side].as_ref().map(|pane| pane.pane.cursor);
        let action = if step > 0 { "cursorDown" } else { "cursorUp" };
        let held = self.keyboard.context;
        let focus = self.focus_side;
        let before = self.panes[side].as_ref().map(|host| host.pane.cursor);
        self.focus_side = side;
        self.keyboard.context = Keys::Listing;
        // The listing's own move, so a filter, the wrap setting and the selection follow it as they do with no card.
        if self.filter_claims(action, cx) {
            self.dispatch(
                Order::Action(ActionEvent::bare(action, Keys::Listing)),
                window,
                cx,
            );
        } else {
            self.input_action(action, window, cx);
        }
        self.record_cursor_step(side, before);
        self.keyboard.context = held;
        self.focus_side = focus;
        let Some(pane) = &self.panes[side] else {
            return;
        };
        let cursor = pane.pane.cursor;
        let listing = pane.pane.held.listing;
        let Some(host) = self
            .quick_look
            .as_mut()
            .filter(|_| previous != Some(cursor))
        else {
            return;
        };
        host.view.read(cx).cancel_prefetch();
        host.follow.pending = None;
        let now = cx.background_executor().now();
        let burst = host
            .follow
            .last
            .replace((now, step))
            .is_some_and(|(last, direction)| direction == step && now - last < BURST_INTERVAL);
        // A folder leaves the current picture in place and cancels the settling file.
        let file = pane.pane.held.row(cursor).is_some_and(|row| !row.dir);
        let next_file = file && host.row != Some(cursor);
        if !next_file {
            host.view.update(cx, |view, cx| view.defer_info(false, cx));
        }
        if next_file {
            let cached = pane.pane.held.row(cursor).is_some_and(|row| {
                let path = crate::navigation::history::join(pane.pane.path(), &row.name);
                host.view
                    .read(cx)
                    .cached_picture(std::path::Path::new(&path))
            });
            if burst && !cached {
                host.view.update(cx, |view, cx| view.defer_info(true, cx));
                host.follow.pending = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(BURST_SETTLE).await;
                    let _ = this.update_in(cx, |shell, window, cx| {
                        if shell.quick_look_open(cx)
                            && shell.panes[side].as_ref().is_some_and(|pane| {
                                pane.pane.cursor == cursor && pane.pane.held.listing == listing
                            })
                        {
                            shell.open_quick_look(side, window, cx);
                        }
                        if let Some(host) = &shell.quick_look {
                            host.view.update(cx, |view, cx| view.defer_info(false, cx));
                        }
                    });
                }));
            } else {
                self.open_quick_look(side, window, cx);
                if let Some(host) = &self.quick_look {
                    host.view.update(cx, |view, cx| view.defer_info(false, cx));
                }
            }
        }
        cx.notify();
    }
}
