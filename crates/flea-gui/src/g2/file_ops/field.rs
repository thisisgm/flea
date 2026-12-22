//! Text input occupies only the existing destination slot; the card retains its own frame and metrics.
use flea::ui_logic_file_ops::card;
use gpui::{
    div, fill, point, prelude::*, px, relative, size, AlignItems, AnyElement, App, AvailableSpace,
    Bounds, ContentMask, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId, GlyphRun, Hitbox, HitboxBehavior, InspectorElementId, LayoutId, Pixels, Style,
    Window,
};
use std::rc::Rc;

mod mount;
#[cfg(test)]
pub(crate) use mount::mount;
pub(crate) use mount::{mount_centered, mount_named, slot, slot_with_lift};

use super::field_view::FieldView;

struct Destination<V: FieldView>(Entity<V>, crate::list::Typeface, Option<Pixels>);

pub(super) struct Prepared {
    hitbox: Hitbox,
    text_top: Pixels,
    selection: Option<(AnyElement, Bounds<Pixels>)>,
    caret: Option<AnyElement>,
    #[cfg(test)]
    caret_bounds: Option<Bounds<Pixels>>,
}

/// The exact inputs and mask used by this Element's last real paint and platform registration.
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Paint {
    pub bounds: Bounds<Pixels>,
    pub mask: Bounds<Pixels>,
    pub text: String,
    pub font: gpui::Font,
    pub pixels: Pixels,
    pub origin: Pixels,
    pub text_top: Pixels,
    pub scroll: Pixels,
    pub selection: Option<Bounds<Pixels>>,
    pub caret: Option<Bounds<Pixels>>,
    pub marked: Option<Bounds<Pixels>>,
    pub input_bounds: Option<Bounds<Pixels>>,
}

// These are the painted selection/caret themselves, preserving the original debug selectors.
fn quad_element(
    name: &'static str,
    bounds: Bounds<Pixels>,
    ink: gpui::Hsla,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut element = div()
        .debug_selector(move || name.into())
        .w(bounds.size.width)
        .h(bounds.size.height)
        // Snap both glyph edges together so the wash and underline end on the same device pixel.
        .child(
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, _| window.paint_quad(fill(bounds, ink)),
            )
            .size_full(),
        )
        .into_any_element();
    let _ = element.prepaint_as_root(
        bounds.origin,
        size(
            AvailableSpace::Definite(bounds.size.width),
            AvailableSpace::Definite(bounds.size.height),
        ),
        window,
        cx,
    );
    element
}

/// The glyph band is a measured typographic leaf, laid out and painted like a card Line.
pub(super) struct Text {
    leaf: LayoutId,
    height: Pixels,
}

impl<V: FieldView> Element for Destination<V> {
    type RequestLayoutState = Text;
    type PrepaintState = Prepared;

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
    ) -> (LayoutId, Text) {
        // Dialog labels use GPUI's snapped line height before the leaf is centered.
        let height = window
            .text_style()
            .line_height
            .to_pixels(self.1.body.into(), window.rem_size());
        let height = self.2.map_or(height, |_| window.pixel_snap(height));
        let leaf = window
            .request_measured_layout(Style::default(), move |_, _, _, _| size(px(0.), height));
        let style = Style {
            display: gpui::Display::Flex,
            size: size(relative(1.).into(), relative(1.).into()),
            align_items: Some(AlignItems::Center),
            ..Style::default()
        };
        (
            window.request_layout(style, [leaf], cx),
            Text { leaf, height },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        text: &mut Text,
        window: &mut Window,
        cx: &mut App,
    ) -> Prepared {
        let (selection_bounds, caret_bounds, palette) = {
            let view = Entity::read(&self.0, cx);
            let entry = view.field_entry();
            let mut drawn = view.field_drawn().borrow_mut();
            drawn.bounds = Some(bounds);
            let style = window.text_style();
            let pixels = self.1.body;
            let mut run = style.to_run(entry.text.len());
            run.font = self.1.font.clone();
            if drawn.line.run.is_none()
                || drawn.line.revision != entry.revision
                || drawn.font.as_ref() != Some(&run.font)
                || drawn.pixels != pixels
                || drawn.revealed != view.field_revealed()
                || drawn.held != view.field_held()
            {
                drawn.font = Some(run.font.clone());
                drawn.pixels = pixels;
                // A private line shapes its bullets, and only when it reshapes, so paint allocates nothing.
                drawn.revealed = view.field_revealed();
                drawn.held = view.field_held();
                let shaped_text = Rc::from(super::field_view::display(view).as_ref());
                drawn.line.set_text_direction(&shaped_text);
                drawn.shaped_text = shaped_text;
                run.len = drawn.shaped_text.len();
                drawn.line.run = Some(Rc::new(GlyphRun::new(window.text_system().layout_line(
                    drawn.shaped_text.as_ref(),
                    pixels,
                    &[run],
                    None,
                ))));
                drawn.line.revision = entry.revision;
            }
            let line = &mut drawn.line;
            let caret = super::field_view::caret(view, line, entry.cursor());
            line.reveal(caret, bounds.size.width);
            if view.field_align_right(window)
                && let Some(run) = &line.run
            {
                let slack = bounds.size.width - run.line().width;
                if slack >= px(0.) {
                    line.scroll = -slack;
                }
            }
            let focused = view.field_shows_focus(window) && view.field_active(window, cx);
            let metrics = super::geometry::Metrics::new(&self.1);
            let origin = bounds.left() - line.scroll;
            let selection_bounds = (focused && !entry.selected.is_empty()).then(|| {
                let (from, to) = super::field_view::span(view, line, &entry.selected);
                Bounds::new(
                    point(
                        origin + from,
                        bounds.top() + (bounds.size.height - px(metrics.selection)) / 2.,
                    ),
                    size(to - from, px(metrics.selection)),
                )
            });
            let caret_bounds = (focused && entry.selected.is_empty()).then(|| {
                Bounds::new(
                    point(
                        (origin + caret).min(bounds.right() - px(card::RULE)),
                        bounds.top() + (bounds.size.height - px(metrics.caret)) / 2.,
                    ),
                    size(px(card::RULE), px(metrics.caret)),
                )
            });
            (selection_bounds, caret_bounds, view.field_palette())
        }; // Release the entity and its drawn-cache borrow before element layout/prepaint uses cx.
        let (selection, caret) = window.with_content_mask(Some(ContentMask { bounds }), |window| {
            (
                selection_bounds.map(|rect| {
                    let quad =
                        quad_element("op1-selection", rect, palette.controls.focus, window, cx);
                    (quad, rect)
                }),
                caret_bounds
                    .map(|rect| quad_element("op1-caret", rect, palette.foreground, window, cx)),
            )
        });
        Prepared {
            hitbox: window.insert_hitbox(bounds, HitboxBehavior::Normal),
            text_top: window.layout_bounds(text.leaf).top() - self.2.unwrap_or(px(0.)),
            selection,
            caret,
            #[cfg(test)]
            caret_bounds,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        text: &mut Text,
        prepared: &mut Prepared,
        window: &mut Window,
        cx: &mut App,
    ) {
        let metrics = super::geometry::Metrics::new(&self.1);
        let (run, origin, active, show_focus, palette, marked, focus, session) = {
            let view = Entity::read(&self.0, cx);
            let entry = view.field_entry();
            let drawn = view.field_drawn().borrow();
            let line = &drawn.line;
            let origin = bounds.left() - line.scroll;
            let active = view.field_active(window, cx);
            let show_focus = active && view.field_shows_focus(window);
            let mid = bounds.top() + (bounds.size.height - px(metrics.selection)) / 2.;
            let marked = entry.marked.as_ref().filter(|_| active).map(|marked| {
                let (from, to) = super::field_view::span(view, line, marked);
                Bounds::new(
                    point(origin + from, mid + px(metrics.selection - card::RULE)),
                    size(to - from, px(card::RULE)),
                )
            });
            (
                line.run.clone(),
                origin,
                active,
                show_focus,
                view.field_palette(),
                marked,
                view.field_focus(),
                entry.session(),
            )
        }; // The actual paint and platform registration below hold no entity or RefCell read.
        let text_ink = Entity::read(&self.0, cx).field_ink();
        window.set_cursor_style(CursorStyle::IBeam, &prepared.hitbox);
        #[cfg(test)]
        let mut painted_mask = bounds;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(run) = &run {
                let draw = |ink, window: &mut Window| {
                    crate::path::paint::paint_run(
                        run,
                        origin,
                        prepared.text_top,
                        text.height,
                        ink,
                        window,
                    );
                };
                draw(text_ink, window);
                if let Some((selection, range)) = &mut prepared.selection {
                    selection.paint(window, cx);
                    let mask = Some(ContentMask { bounds: *range });
                    window.with_content_mask(mask, |window| {
                        draw(palette.controls.on_accent, window);
                    });
                }
            }
            // Window activation masks the cue without changing the input handler's session.
            if show_focus {
                // The preedit underline tells composing text from the committed draft.
                if let Some(marked) = marked {
                    window.paint_quad(fill(marked, palette.foreground));
                }
                if let Some(caret) = &mut prepared.caret {
                    caret.paint(window, cx);
                }
            }
            #[cfg(test)]
            {
                painted_mask = window.content_mask().bounds;
            }
        });
        #[cfg(test)]
        let mut input_bounds = None;
        let mut registered = None;
        if active && let Some(focus) = &focus {
            window.handle_input(focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
            registered = session;
            #[cfg(test)]
            {
                input_bounds = Some(bounds);
            }
        }
        // Platform callbacks reach this handler until the next paint, so they carry this session only.
        Entity::read(&self.0, cx)
            .field_drawn()
            .borrow_mut()
            .line
            .registered = registered;
        #[cfg(test)]
        {
            let view = Entity::read(&self.0, cx);
            let drawn = view.field_drawn().borrow();
            let paint = Paint {
                bounds,
                mask: painted_mask,
                text: drawn.shaped_text.to_string(),
                font: self.1.font.clone(),
                pixels: self.1.body,
                origin,
                text_top: prepared.text_top,
                scroll: drawn.line.scroll,
                selection: prepared.selection.as_ref().map(|(_, bounds)| *bounds),
                caret: prepared.caret_bounds,
                marked,
                input_bounds,
            };
            drop(drawn);
            view.field_drawn().borrow_mut().paint = Some(paint);
        }
    }
}
