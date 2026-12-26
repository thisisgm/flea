//! The chooser's existing filename and query slots share one shaped input leaf.
use crate::list::{Palette, Typeface};
use crate::path::{
    entry::Entry,
    field::{paint_selection, Line},
};
use gpui::{
    fill, point, px, relative, size, AnyElement, App, Bounds, ContentMask, Context, DispatchPhase,
    Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    GlobalElementId, GlyphRun, InspectorElementId, IntoElement, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Style, Window,
};
use std::{cell::RefCell, rc::Rc};

// Band heights of the plain field and the filter field.
const FIELD_BAND: f32 = 20.;
const FILTER_BAND: f32 = 18.;

#[derive(Default)]
pub(super) struct Drawn {
    pub line: Line,
    pub bounds: Option<Bounds<Pixels>>,
    font: Option<gpui::Font>,
    pixels: Pixels,
    generation: u64,
    // A left press in the field started a selection, which its drag extends past the field until release.
    selecting: bool,
}

impl Drawn {
    // The entry index nearest window x, and the glyph under it, on the line as it was last drawn.
    fn at(&self, x: Pixels) -> (usize, Option<usize>) {
        let x = x - self.bounds.map_or(px(0.), |bounds| bounds.left()) + self.line.scroll;
        let run = self.line.run.as_ref();
        let under = run.and_then(|run| run.line().index_for_x(x));
        (self.line.index_for(x), under)
    }
}

pub(super) trait EntryHost: EntityInputHandler + Sized + 'static {
    fn entry(&self) -> &Entry;
    fn entry_mut(&mut self) -> &mut Entry;
    fn drawn(&self) -> &RefCell<Drawn>;
    fn focus(&self) -> &FocusHandle;
    fn active(&self, window: &Window, cx: &App) -> bool;
    fn changed(&mut self, cx: &mut Context<Self>);

    /// The character a command caret stands on while keys are commands and no text may enter the line.
    fn command_caret(&self) -> Option<std::ops::Range<usize>> {
        None
    }

    fn accepts(&self, window: &Window, cx: &App) -> bool {
        self.active(window, cx)
            && self.command_caret().is_none()
            && self.drawn().borrow().line.accepts(self.entry())
    }

    /// A left press places the caret, Shift extends, a double click takes the word and a third the line, as the rename field does.
    fn pointer_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(self.focus(), cx);
        let (at, under) = self.drawn().borrow().at(event.position.x);
        let entry = self.entry_mut();
        match event.click_count {
            1 if event.modifiers.shift => entry.select_to(at),
            1 => entry.move_to(at),
            2 => entry.select_word(under.unwrap_or(entry.text.len())),
            _ => entry.select_all(),
        }
        self.drawn().borrow_mut().selecting = event.click_count == 1;
        cx.stop_propagation();
        cx.notify();
    }
}

pub(super) struct Input<T: EntryHost> {
    host: Entity<T>,
    face: Typeface,
    strip: Option<Rc<RefCell<crate::g2::listing_filter::strip::StripState>>>,
}

impl<T: EntryHost> Input<T> {
    pub fn new(host: Entity<T>, face: Typeface) -> Self {
        Self {
            host,
            face,
            strip: None,
        }
    }

    pub fn strip(
        mut self,
        state: Rc<RefCell<crate::g2::listing_filter::strip::StripState>>,
    ) -> Self {
        self.strip = Some(state);
        self
    }

    // While a press selects, a drag anywhere in the window extends it and the release ends it, as the rename field captures them.
    fn capture_drag(&self, window: &mut Window) {
        let moving = self.host.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            moving.update(cx, |host, cx| {
                let mut drawn = host.drawn().borrow_mut();
                if !drawn.selecting {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    drawn.selecting = false;
                    return;
                }
                let (at, _) = drawn.at(event.position.x);
                drop(drawn);
                host.entry_mut().select_to(at);
                cx.stop_propagation();
                cx.notify();
            });
        });
        let host = self.host.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                return;
            }
            host.update(cx, |host, cx| {
                if std::mem::take(&mut host.drawn().borrow_mut().selecting) {
                    cx.stop_propagation();
                }
            });
        });
    }
}

impl<T: EntryHost> Element for Input<T> {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = Palette;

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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut child = self.strip.as_ref().map(|state| {
            crate::g2::listing_filter::strip::StripElement::for_pane(state.clone())
                .into_any_element()
        });
        let children = child.as_mut().map(|child| child.request_layout(window, cx));
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, children, cx), child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Palette {
        if let Some(child) = child {
            child.prepaint(window, cx);
        }
        let slot = self
            .strip
            .as_ref()
            .and_then(|state| state.borrow().laid)
            .map_or(bounds, |laid| {
                let gap = laid.query.left() - laid.mark.right();
                // Leave part of the inter-label gap for the caret and fractional glyph advances.
                let limit = laid.way_out.left() - gap;
                let right = laid
                    .summary
                    .map_or(limit, |summary| (summary.left() - gap / 2.).min(limit));
                // The editable overlay repaints the query ground. Leave the bottom rule intact.
                Bounds::new(
                    laid.query.origin,
                    size(
                        (right - laid.query.left()).max(px(0.)),
                        laid.rule.top() - laid.query.top(),
                    ),
                )
            });
        let host = self.host.read(cx);
        let entry = host.entry();
        let mut drawn = host.drawn().borrow_mut();
        drawn.bounds = Some(slot);
        if drawn.line.run.is_none()
            || drawn.line.revision != entry.revision
            || drawn.generation != entry.generation
            || drawn.font.as_ref() != Some(&self.face.font)
            || drawn.pixels != self.face.body
        {
            let mut run = window.text_style().to_run(entry.text.len());
            run.font = self.face.font.clone();
            drawn.line.run = Some(Rc::new(GlyphRun::new(window.text_system().layout_line(
                &entry.text,
                self.face.body,
                &[run],
                None,
            ))));
            drawn.font = Some(self.face.font.clone());
            drawn.pixels = self.face.body;
            drawn.generation = entry.generation;
            drawn.line.revision = entry.revision;
            drawn.line.set_text_direction(&entry.text);
        }
        let line = &mut drawn.line;
        let caret = line.entry_caret(entry, entry.cursor());
        line.reveal(caret, slot.size.width);
        Palette::inherited(
            &window.text_style(),
            cx.try_global::<crate::palette::Theme>()
                .copied()
                .unwrap_or_default(),
        )
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        palette: &mut Palette,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = child {
            child.paint(window, cx);
        }
        let host = self.host.read(cx);
        let active = host.active(window, cx);
        let paint_active = active && window.is_window_active();
        let entry = host.entry();
        let command = host.command_caret();
        // Without a handler the platform types nothing and its input method stays off.
        let typing = active && command.is_none();
        // A command caret washes its character as a selection does; an empty line keeps the thin caret.
        let washed = if entry.selected.is_empty() {
            command.unwrap_or_default()
        } else {
            entry.selected.clone()
        };
        let mut drawn = host.drawn().borrow_mut();
        let Some(bounds) = drawn.bounds else { return };
        let line = &drawn.line;
        let origin = bounds.left() - line.scroll;
        let strip_focused = self.strip.as_ref().map(|strip| strip.borrow().text.caret);
        let filter = strip_focused.is_some();
        let band = if filter { FILTER_BAND } else { FIELD_BAND };
        let top = bounds.top() + (bounds.size.height - px(band)) / 2.;
        // An editable line keeps its text, selection and caret together in a mirrored window.
        window.with_unmirrored(bounds, |window| {
            if let Some(focused) = strip_focused {
                let (field, _, outline) =
                    crate::controls::field_paint(palette.controls, focused, false);
                let inset = px(outline);
                let ground = Bounds::new(
                    point(bounds.left(), bounds.top() + inset),
                    size(
                        bounds.size.width,
                        (bounds.size.height - inset * 2.).max(px(0.)),
                    ),
                );
                window.paint_quad(fill(ground, field));
            }
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                if let Some(run) = &line.run {
                    let draw = |ink, window: &mut Window| {
                        crate::path::paint::paint_run(
                            run,
                            origin,
                            bounds.top(),
                            bounds.size.height,
                            ink,
                            window,
                        );
                    };
                    draw(palette.foreground, window);
                    if paint_active && !washed.is_empty() {
                        let (from, to) = line.entry_span(entry, &washed);
                        let range =
                            Bounds::new(point(origin + from, top), size(to - from, px(band)));
                        paint_selection(range, &palette.controls, window, draw);
                    }
                }
                if paint_active {
                    if let Some(marked) = &entry.marked {
                        let (from, to) = line.entry_span(entry, marked);
                        window.paint_quad(fill(
                            Bounds::new(
                                point(origin + from, top + px(band - 1.)),
                                size(to - from, px(1.)),
                            ),
                            palette.foreground,
                        ));
                    }
                    if washed.is_empty() {
                        let height = if filter { 13. } else { 16. };
                        let caret = Bounds::new(
                            point(
                                origin + line.entry_caret(entry, entry.cursor()) + px(1.),
                                bounds.top() + (bounds.size.height - px(height)) / 2.,
                            ),
                            size(px(if filter { 2. } else { 1. }), px(height)),
                        );
                        window.paint_quad(fill(
                            caret,
                            if filter {
                                palette.controls.focus
                            } else {
                                palette.foreground
                            },
                        ));
                    }
                }
            })
        });
        let focus = host.focus().clone();
        drawn.line.registered = typing.then(|| entry.session()).flatten();
        drawn.selecting &= active;
        let selecting = drawn.selecting;
        drop(drawn);
        if typing {
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.host.clone()),
                cx,
            );
        }
        if selecting {
            self.capture_drag(window);
        }
    }
}

pub(super) fn accessible<T: EntryHost>(
    field: gpui::Stateful<gpui::Div>,
    host: &T,
    window: &Window,
    cx: &Context<T>,
) -> gpui::Stateful<gpui::Div> {
    use gpui::prelude::*;
    if !window.is_a11y_active() || !host.active(window, cx) {
        return field.role(gpui::Role::TextInput);
    }
    crate::accessibility::text::bind(field, host.entry(), &cx.entity(), |host, request, _| {
        request.apply(host.entry_mut())
    })
}

impl super::Picker {
    pub(super) fn accessible_line(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        use crate::accessibility::query;
        if !window.is_a11y_active() || !self.focus.is_focused(window) {
            return None;
        }
        let locale = &self.locale.catalog;
        if self.active(window, cx) {
            let field = query::slot(
                self.entry().generation,
                locale.tr("keys.action.filter"),
                self.drawn().borrow().bounds,
            );
            return Some(accessible(field, self, window, cx));
        }
        query::query(
            self.search.input.as_ref()?,
            self,
            locale.tr("keys.action.search"),
            window,
            cx,
        )
    }
}
