//! What the card does with a control press and with each key-table action (PreviewKeys.act).
use super::*;

/// What the overlay asks of its host; the listing never sees the pointer event that caused one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Closed,
    OpenWith,
    CopyPatch,
    PictureReady,
    PluginPage(i32),
    Follow(i32),
}

/// A control on the card that takes the pointer and the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Control(usize),
    /// A mounted view's bar word: Rendered or Source, a sheet, a plate.
    Word(usize),
    /// A mounted view's strip control, by its index in the view's own strip.
    Strip(usize),
    Volume,
    CopyPatch,
    Close,
    OpenWith,
}

impl QuickLook {
    /// A card control answered; a disabled one never reaches here.
    pub fn activate(&mut self, hit: Hit, cx: &mut Context<Self>) {
        if self.subject.is_none() {
            return;
        }
        match hit {
            Hit::Close => self.close(cx),
            Hit::Volume => {}
            Hit::OpenWith => cx.emit(Event::OpenWith),
            Hit::CopyPatch => cx.emit(Event::CopyPatch),
            Hit::Word(index) => {
                if let Some(doc) = self.subject.as_ref().and_then(|s| s.body.doc()).cloned() {
                    let waiting = self.waiting(cx);
                    doc.word(index, cx);
                    self.rearm_waiting(waiting, cx);
                    cx.notify();
                }
            }
            Hit::Strip(index) => {
                if self.plugin_control(index, cx) {
                    return;
                }
                if let Some(doc) = self.subject.as_ref().and_then(|s| s.body.doc()).cloned() {
                    let outcome = doc.press(index, cx);
                    self.follow_outcome(outcome, cx);
                }
            }
            Hit::Control(index) => {
                let glyph = self
                    .subject
                    .as_ref()
                    .and_then(|s| s.body.controls().get(index).copied());
                if glyph.is_some_and(|c| c.enabled && c.glyph == glyph::Glyph::Maximize) {
                    self.set_expanded(!self.expanded, cx);
                }
            }
        }
    }

    /// The PDF strip's walk when PdfViewer holds the keyboard: its controls, then Open With, the pane's one action, then Close.
    pub(super) fn strip(&self) -> Option<Vec<(Hit, bool)>> {
        let controls = self.subject.as_ref()?.body.controls();
        if controls.is_empty() {
            return None;
        }
        let mut walk: Vec<(Hit, bool)> = controls
            .iter()
            .enumerate()
            .map(|(i, c)| (Hit::Control(i), c.enabled))
            .collect();
        walk.extend([(Hit::OpenWith, true), (Hit::Close, true)]);
        Some(walk)
    }

    /// PdfViewer's keys (PreviewKeys.pdfAction); Space and Escape still close every kind.
    pub(super) fn strip_action(
        &mut self,
        walk: &[(Hit, bool)],
        action: &str,
        cx: &mut Context<Self>,
    ) -> Command {
        if matches!(action, "preview" | "escape" | "focusPreview") {
            self.close(cx);
            return Command::Close;
        }
        let controls: Vec<keys::Control> = walk
            .iter()
            .map(|&(_, enabled)| keys::Control {
                enabled,
                visible: true,
            })
            .collect();
        let index = self
            .focused
            .and_then(|f| walk.iter().position(|(h, _)| *h == f))
            .map_or(-1, |i| i as i32);
        match keys::pdf_action(action, Some(&controls), index) {
            PdfCommand::Focus(i) => {
                self.focused = walk.get(i as usize).map(|(h, _)| *h);
                cx.notify();
                Command::Nothing
            }
            PdfCommand::Activate(i) => {
                self.activate(walk[i].0, cx);
                Command::Nothing
            }
            PdfCommand::ToggleExpand => {
                self.set_expanded(!self.expanded, cx);
                Command::ToggleExpand
            }
            // A PDF that could not be read has no page to turn, zoom or scroll.
            _ => Command::Nothing,
        }
    }

    /// One named action while Quick Look holds the keyboard.
    pub fn action(&mut self, action: &str, cx: &mut Context<Self>) -> Command {
        if action == "quickLookInfo" {
            self.info.shown = !self.info.shown && self.is_open();
            cx.notify();
            return Command::Nothing;
        }
        if matches!(action, "lookPrevious" | "lookNext")
            && self.plugin_pager().is_none()
            && self.subject.as_ref().is_some_and(|subject| {
                !subject.body.is_compare()
                    && !subject.body.doc().is_some_and(|doc| {
                        matches!(
                            doc.view,
                            super::doc::View::Model(_) | super::doc::View::Office(_)
                        )
                    })
            })
        {
            return Command::Follow(if action == "lookPrevious" { -1 } else { 1 });
        }
        let action = match action {
            "lookPrevious" => "seekBack",
            "lookNext" => "seekForward",
            _ => action,
        };
        if self.is_revealed()
            && let Some(command) = self.plugin_page_action(action, cx)
        {
            return command;
        }
        // A refused read draws the calm card, which takes the keys of a card with no document.
        let calm = self.calm_body(cx);
        if calm.is_none()
            && let Some(doc) = self.subject.as_ref().and_then(|s| s.body.doc()).cloned()
            && let Some(command) = self.doc_action(&doc, action, cx)
        {
            return command;
        }
        if let Some(walk) = self.strip() {
            return self.strip_action(&walk, action, cx);
        }
        if self.picture_action(action, cx) {
            return Command::Nothing;
        }
        let subject = self.subject.as_ref();
        let refusal = self.svg.as_ref().and_then(|s| s.refusal);
        let shown = subject.map(|s| self.shown_body(s, refusal, cx));
        let body = shown.as_deref();
        let has_bar =
            body.is_some_and(|b| self.body_has_bar(b)) || self.expanded_image_has_close(body);
        let doc = body.and_then(|b| b.doc()).cloned();
        let surface = Surface {
            html_rendered: doc.as_ref().is_some_and(|d| d.html_rendered(cx)),
            is_document: doc.as_ref().is_some_and(|d| d.kind() == "text"),
            is_media: subject.is_some_and(|s| matches!(s.state, State::Video | State::Audio)),
            is_pdf: subject.is_some_and(|s| s.state == State::Pdf),
            is_compare: subject.is_some_and(|s| s.body.is_compare()),
            has_bar,
            close_focused: self.focused == Some(Hit::Close),
        };
        let open_with = body.is_some_and(|b| b.offers_open_with());
        if open_with && has_bar && matches!(action, "focusNext" | "focusPrevious" | "open") {
            return self.strip_action(&[(Hit::OpenWith, true), (Hit::Close, true)], action, cx);
        }
        let command = keys::act(action, surface);
        if let (Command::ScrollDocument(rows), Some(doc)) = (command, doc) {
            doc.scroll(rows.into(), cx);
        }
        match command {
            Command::Close => self.close(cx),
            Command::Follow(step) => cx.emit(Event::Follow(step)),
            Command::ToggleExpand => self.set_expanded(!self.expanded, cx),
            Command::CopyPatch => cx.emit(Event::CopyPatch),
            // Compare's Tab walk: Copy Patch, then Close, round again; a refusal has Close alone.
            Command::CompareFocus(back) => {
                let walk: &[Hit] = if subject.is_some_and(|s| matches!(s.body, Body::Diff { .. })) {
                    &[Hit::CopyPatch, Hit::Close]
                } else {
                    &[Hit::Close]
                };
                let at = self.focused.and_then(|f| walk.iter().position(|w| *w == f));
                let next = match (at, back) {
                    (None, false) => 0,
                    (None, true) => walk.len() - 1,
                    (Some(i), false) => (i + 1) % walk.len(),
                    (Some(i), true) => (i + walk.len() - 1) % walk.len(),
                };
                self.focused = Some(walk[next]);
                cx.notify();
            }
            Command::Nothing if action == "open" && self.focused.is_some() => {
                if let Some(hit) = self.focused {
                    self.activate(hit, cx);
                }
            }
            Command::ToggleCloseFocus => {
                self.focused = (self.focused != Some(Hit::Close)).then_some(Hit::Close);
                cx.notify();
            }
            // With no bar, Tab walks to the card's one action, the DialogButton focus a framed button takes.
            Command::Nothing if open_with && !has_bar && action.starts_with("focus") => {
                self.focused = (self.focused != Some(Hit::OpenWith)).then_some(Hit::OpenWith);
                cx.notify();
            }
            _ => {}
        }
        command
    }
}

#[cfg(test)]
mod name_bar_tests {
    use super::*;
    use crate::g2::quick_look_overlay::{raster::RasterRefusal, Subject};
    use flea::{
        jsondoc,
        ui_logic_preview_core::{kinds::State, rect::Shape},
    };
    use gpui::{px, TestAppContext, VisualTestContext};
    use std::sync::Arc;

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked_with_frame();
    }

    #[gpui::test]
    fn name_bar_too_large_picture_skips_hidden_close_focus(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (look, mut cx) =
            cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
        let on = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).unwrap();
        for body in [
            Body::Image {
                path: "/too-large/huge.png".into(),
                w: 8000.,
                h: 6000.,
            },
            Body::Link {
                path: "/too-large/huge.png".into(),
                w: 8000.,
                h: 6000.,
                target: "→ huge.png".into(),
            },
        ] {
            look.update(&mut cx, |look, cx| {
                look.manual_raster = true;
                look.apply_preview_settings(&on, cx);
                look.open(
                    Subject {
                        name: "huge.png".into(),
                        hidden: false,
                        icon: "image-x-generic".into(),
                        mode: 0o100644,
                        state: State::Image,
                        shape: Shape::unknown(State::Image),
                        body,
                    },
                    true,
                    cx,
                );
            });
            draw(&mut cx);
            look.update(&mut cx, |look, cx| {
                look.svg.as_mut().expect("raster slot").refusal = Some(RasterRefusal::TooLarge);
                cx.notify();
            });
            draw(&mut cx);
            assert!(cx.debug_bounds("pv1-bar").is_none(), "calm card has no bar");
            assert!(
                cx.debug_bounds("pv1-close").is_none(),
                "calm card draws no Close"
            );
            look.update(&mut cx, |look, cx| {
                look.action("focusNext", cx);
                assert_ne!(look.focused, Some(Hit::Close));
                assert_eq!(look.focused, Some(Hit::OpenWith));
                look.action("open", cx);
                assert!(
                    look.is_open(),
                    "Enter on Open With does not close Quick Look"
                );
            });
        }
        cx.update(|window, _| window.remove_window());
    }

    #[gpui::test]
    fn name_bar_raw_and_zoom_layout_sit_between_top_bar_and_bottom_strip(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (look, mut cx) =
            cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
        let on = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).unwrap();
        let off = jsondoc::parse(r#"{"preview":{"nameBar":false}}"#).unwrap();
        look.update(&mut cx, |look, cx| {
            look.manual_raster = true;
            look.apply_preview_settings(&on, cx);
            look.open(
                Subject {
                    name: "camera.dng".into(),
                    hidden: false,
                    icon: "image-raw".into(),
                    mode: 0o100644,
                    state: State::Image,
                    shape: Shape::unknown(State::Image),
                    body: Body::Raw {
                        path: "/raw-name-bar/embedded.jpg".into(),
                        w: 3000.,
                        h: 2000.,
                        caption: "Embedded JPEG preview".into(),
                    },
                },
                true,
                cx,
            );
        });
        draw(&mut cx);
        look.update(&mut cx, |look, cx| {
            let image = crate::image_frame::still(image::RgbaImage::new(30, 20));
            let profile = super::super::backdrop::analyze(&image);
            look.land_raster(Arc::new(image), profile, true, None, cx);
        });
        draw(&mut cx);
        let card = cx.debug_bounds("pv1-card").expect("raw card draws");
        let bar = cx.debug_bounds("pv1-bar").expect("raw name bar draws");
        let caption = cx.debug_bounds("pv1-caption").expect("raw caption draws");
        let picture = cx.debug_bounds("pv1-picture").expect("raw picture draws");
        assert_eq!(bar.origin.y, card.origin.y + px(1.));
        assert_eq!(bar.size.height, px(34.));
        assert_eq!(bar.size.width, picture.size.width);
        assert_eq!(card.size.width, picture.size.width + px(2.));
        assert_eq!(
            caption.origin.y + caption.size.height,
            card.origin.y + card.size.height - px(1.)
        );
        assert_eq!(picture.origin.x, card.origin.x + px(1.));
        assert_eq!(picture.origin.y, bar.origin.y + bar.size.height);
        assert_eq!(picture.origin.y + picture.size.height, caption.origin.y);

        // Zoom in with nameBar on: scroll viewport matches painted surface between bar and zoom strip.
        look.update(&mut cx, |look, cx| {
            look.action("zoomIn", cx);
        });
        draw(&mut cx);
        let surface_on = cx.debug_bounds("pv1-surface").expect("zoomed surface");
        let view_on = look.read_with(&cx, |look, _| look.scroll.view.expect("scroll viewport"));
        assert_eq!(view_on.bounds, surface_on);
        assert_eq!(
            surface_on.origin.y,
            card.origin.y + px(1.) + bar.size.height
        );
        assert_eq!(
            surface_on.size.height,
            card.size.height - px(2.) - bar.size.height - bar.size.height
        );

        // Live toggle off while zoomed: bar and frame leave and viewport rises to the unframed card top.
        look.update(&mut cx, |look, cx| look.apply_preview_settings(&off, cx));
        draw(&mut cx);
        assert!(cx.debug_bounds("pv1-bar").is_none());
        let card_off = cx.debug_bounds("pv1-card").expect("unframed card off");
        let surface_off = cx.debug_bounds("pv1-surface").expect("zoomed surface off");
        let view_off = look.read_with(&cx, |look, _| {
            look.scroll.view.expect("scroll viewport off")
        });
        assert_eq!(view_off.bounds, surface_off);
        assert_eq!(surface_off.origin.y, card_off.origin.y);
        assert_eq!(
            surface_off.size.height,
            card_off.size.height - bar.size.height
        );
        cx.update(|window, _| window.remove_window());
    }
}
