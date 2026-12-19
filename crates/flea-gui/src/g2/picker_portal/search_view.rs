//! The picker's search strip: wraps file_search::strip::StripElement with live caret, selection, IME, and scope clicks.
use super::picker::Picker;
use super::search_input::SearchInput;
use crate::{
    g2::file_search::strip::{
        Palette, StripElement, StripState, Words, CARET_GAP, CARET_H, CARET_W, GAP, HAIRLINE,
        HEIGHT,
    },
    list::Typeface,
    path::entry::Entry,
    strips::query_input::{place, SELECTION},
};
use gpui::{
    div, fill, point, prelude::*, px, relative, size, AnyElement, App, Bounds, ContentMask,
    Context, DispatchPhase, Element, ElementId, ElementInputHandler, Entity, FocusHandle,
    GlobalElementId, GlyphRun, InspectorElementId, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, TextRun, WeakEntity, Window,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn query_index(strip: &StripState, x: Pixels) -> Option<(usize, Option<usize>)> {
    let bounds = strip.edit.bounds.get()?;
    let line = strip.edit.line.borrow();
    let rel = x - bounds.left() + line.scroll;
    let under = line
        .run
        .as_ref()
        .and_then(|run| run.line().index_for_x(rel));
    Some((line.index_for(rel), under))
}

pub struct SearchStripView {
    picker: WeakEntity<Picker>,
    selecting: Rc<Cell<bool>>,
}

impl SearchStripView {
    pub fn new(picker: WeakEntity<Picker>) -> Self {
        Self {
            picker,
            selecting: Rc::new(Cell::new(false)),
        }
    }
}

impl Render for SearchStripView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(picker_entity) = self.picker.upgrade() else {
            return div().into_any_element();
        };
        let face = if cx.try_global::<crate::presentation::Fonts>().is_some() {
            Typeface::for_window(window, cx)
        } else {
            picker_entity
                .read(cx)
                .search
                .strip
                .borrow()
                .typeface
                .clone()
        };
        let input = picker_entity.update(cx, |picker, cx| {
            let mut strip = picker.search.strip.borrow_mut();
            if strip.typeface != face {
                strip.typeface = face.clone();
                strip.prepared = None;
            }
            drop(strip);
            let generation = picker.search.owner.entry.borrow().session()?;
            if picker
                .search
                .input
                .as_ref()
                .is_none_or(|input| input.read(cx).generation != generation)
            {
                let strip = picker.search.strip.borrow();
                let adapter = SearchInput {
                    picker: cx.weak_entity(),
                    generation,
                    entry: picker.search.owner.entry.clone(),
                    line: strip.edit.line.clone(),
                    bounds: strip.edit.input_bounds.clone(),
                };
                picker.search.input = Some(cx.new(|_| adapter));
            }
            picker.search.input.clone()
        });
        let picker = picker_entity.read(cx);
        let mut words = picker.search.owner.words(
            &picker.locale.catalog,
            &picker.listing.location,
            &picker.browse.home,
            false,
        );
        let typing = words.typing;
        if typing && input.is_some() {
            words.typing = false;
        }
        let strip_state = picker.search.strip.clone();
        let entry = picker.search.owner.entry.clone();
        let focus = picker.focus.clone();
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let palette = Palette::from_list(&crate::list::Palette::inherited(
            &window.text_style(),
            theme,
        ));
        let height = crate::list::Metrics::for_typeface(&face).header;
        let picker_click = self.picker.clone();
        let strip_click = strip_state.clone();
        let selecting_click = self.selecting.clone();
        div()
            .flex_none()
            .w_full()
            .h(px(height))
            .debug_selector(|| "picker-search-strip".into())
            .on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, window, cx| {
                    let (scope, query_hit) = {
                        let strip = strip_click.borrow();
                        let scope = match (strip.bounds, &strip.prepared) {
                            (Some(bounds), Some(prepared)) => {
                                let x = f32::from(event.position.x - bounds.origin.x);
                                x >= prepared.boxes.scope_x
                                    && x < prepared.boxes.scope_x + prepared.boxes.scope_w
                            }
                            _ => false,
                        };
                        let query_hit = (!scope)
                            .then(|| query_index(&strip, event.position.x))
                            .flatten();
                        (scope, query_hit)
                    };
                    if let Some(picker) = picker_click.upgrade() {
                        picker.update(cx, |picker, cx| {
                            window.focus(&picker.focus, cx);
                            if scope {
                                selecting_click.set(false);
                                picker.search_click_scope(cx);
                            } else {
                                if !picker.search.typing() {
                                    picker.search_action("search", window, cx);
                                }
                                if let Some((at, under)) = query_hit {
                                    let mut entry = picker.search.owner.entry.borrow_mut();
                                    match event.click_count {
                                        1 if event.modifiers.shift => entry.select_to(at),
                                        1 => entry.move_to(at),
                                        2 => {
                                            let end = entry.text.len();
                                            entry.select_word(under.unwrap_or(end));
                                        }
                                        _ => entry.select_all(),
                                    }
                                    selecting_click.set(event.click_count == 1);
                                    cx.notify();
                                }
                            }
                        });
                    }
                    cx.stop_propagation();
                },
            )
            .child(SearchStripElement {
                picker: self.picker.clone(),
                words: Rc::new(words),
                palette,
                state: strip_state,
                entry,
                selecting: self.selecting.clone(),
                input: typing
                    .then_some((input, focus))
                    .and_then(|(i, f)| i.map(|i| (i, f))),
            })
            .into_any_element()
    }
}

struct SearchStripElement {
    picker: WeakEntity<Picker>,
    words: Rc<Words>,
    palette: Palette,
    state: Rc<RefCell<StripState>>,
    entry: Rc<RefCell<Entry>>,
    selecting: Rc<Cell<bool>>,
    input: Option<(Entity<SearchInput>, FocusHandle)>,
}

impl Element for SearchStripElement {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut child = StripElement::new(self.words.clone(), self.palette, self.state.clone())
            .into_any_element();
        let child_id = child.request_layout(window, cx);
        let style = gpui::Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..gpui::Style::default()
        };
        (window.request_layout(style, [child_id], cx), child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.prepaint(window, cx);
        if self.input.is_none() {
            return;
        }
        let mut state = self.state.borrow_mut();
        let Some(prepared) = &state.prepared else {
            return;
        };
        let boxes = prepared.boxes;
        let height = crate::list::Metrics::for_typeface(&state.typeface).header;
        let scale = height / HEIGHT;
        let entry = self.entry.borrow();
        let run = {
            let text_run = TextRun {
                len: entry.text.len(),
                font: state.typeface.font.clone(),
                color: gpui::Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            Rc::new(GlyphRun::new(window.text_system().layout_line(
                &entry.text,
                state.typeface.body,
                &[text_run],
                None,
            )))
        };
        let right = if boxes.scope_w > 0. {
            (boxes.scope_x - GAP * scale).min(boxes.way_x - GAP * scale)
        } else {
            boxes.way_x - GAP * scale
        };
        let slot = Bounds::new(
            point(bounds.left() + px(boxes.query_x), bounds.top()),
            size(px((right - boxes.query_x).max(0.)), px(height - HAIRLINE)),
        );
        let band = Bounds::new(
            point(
                slot.left(),
                bounds.top() + px((height - CARET_H * scale) / 2.),
            ),
            size(slot.size.width, px(CARET_H * scale)),
        );
        let draw = &mut state.edit;
        let mut line = draw.line.borrow_mut();
        line.run = Some(run);
        line.right_to_left = crate::path::entry::right_to_left(&entry.text);
        let placed = place(
            &mut line,
            &entry,
            band,
            px(CARET_W * scale),
            px(CARET_GAP * scale),
        );
        draw.bounds.set(Some(slot));
        draw.input_bounds.set(Some(band));
        draw.caret = placed.caret;
        draw.marked = placed.marked;
        draw.selection = placed.selection;
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
        let Some((input, focus)) = &self.input else {
            self.selecting.set(false);
            return;
        };
        let state = self.state.borrow();
        let draw = &state.edit;
        let Some(bounds) = draw.bounds.get() else {
            return;
        };
        let palette = self.palette;
        let height = crate::list::Metrics::for_typeface(&state.typeface).header;
        let session = self.entry.borrow().session();
        let line = draw.line.borrow();
        window.with_unmirrored(bounds, |window| {
            window.paint_quad(fill(bounds, palette.surface));
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                if let Some(selection) = draw.selection {
                    window.paint_quad(fill(selection, palette.accent.opacity(SELECTION)));
                }
                if let Some(run) = &line.run {
                    let glyph = run.line();
                    let baseline = window.pixel_snap(
                        bounds.top()
                            + (px(height) - glyph.ascent - glyph.descent) / 2.
                            + glyph.ascent,
                    );
                    let _ = window.paint_glyph_run(
                        point(bounds.left() - line.scroll, baseline),
                        run,
                        palette.foreground,
                    );
                }
                if let Some(marked) = draw.marked {
                    window.paint_quad(fill(marked, palette.foreground));
                }
                if let Some(caret) = draw.caret {
                    window.paint_quad(fill(caret, palette.accent));
                }
            });
        });
        drop(line);
        draw.line.borrow_mut().registered = session;
        drop(state);
        window.handle_input(focus, ElementInputHandler::new(bounds, input.clone()), cx);
        if self.selecting.get() {
            let (picker, state, entry, selecting) = (
                self.picker.clone(),
                self.state.clone(),
                self.entry.clone(),
                self.selecting.clone(),
            );
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || !selecting.get() {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    selecting.set(false);
                    return;
                }
                if let Some((at, _)) = query_index(&state.borrow(), event.position.x) {
                    entry.borrow_mut().select_to(at);
                    if let Some(picker) = picker.upgrade() {
                        picker.update(cx, |_, cx| cx.notify());
                    }
                    cx.stop_propagation();
                }
            });
            let selecting = self.selecting.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture
                    && event.button == MouseButton::Left
                    && selecting.replace(false)
                {
                    cx.stop_propagation();
                }
            });
        }
    }
}
