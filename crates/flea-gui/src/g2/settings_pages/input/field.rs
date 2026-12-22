//! A shaped text leaf in the existing field chrome, also mounted invisibly while the key sheet awaits its first query.
use super::{session::SessionInput, Host};
use crate::leaf::{fill_parent, Leaf, Painted};
use crate::list::Typeface;
use crate::path::paint::paint_run;
use gpui::{
    div, fill, point, prelude::*, px, size, App, Bounds, ContentMask, CursorStyle, Entity,
    EntityInputHandler, GlyphRun, Hitbox, HitboxBehavior, LayoutId, MouseButton, Pixels, Window,
};
use std::rc::Rc;

pub(crate) struct Field<T>(Entity<T>, Typeface, bool);

impl<T: Host + EntityInputHandler> Field<T> {
    pub fn mount(
        view: Entity<T>,
        host: &T,
        typeface: &Typeface,
        visible: bool,
        window: &Window,
        label: Option<&str>,
    ) -> Painted<crate::locale_geometry::Unmirrored> {
        let down = view.downgrade();
        let moved = view.downgrade();
        let menu = view.downgrade();
        let slot = crate::path::text_menu::Slot::new(
            view.clone(),
            super::editor_menu::<T>,
            super::text_menu_answer::<T>,
        );
        let field = div()
            .id(("settings-text-input", host.editor().entry.generation))
            .flex_1()
            .min_w_0()
            .h_full()
            .when(window.is_a11y_active(), |field| {
                let name = label
                    .map(str::to_owned)
                    .unwrap_or_else(|| host.input_catalog().tr("keys.search"));
                let field = field.role(gpui::Role::TextInput).aria_label(name);
                if host.draft().is_none() || host.editor().retired {
                    return field.a11y_synthetic_children(|tree| tree.parent_node().set_disabled());
                }
                crate::accessibility::text::bind(
                    field.when(host.live_input(window), |field| {
                        field.aria_active_descendant()
                    }),
                    &host.editor().entry,
                    &view,
                    |host, request, _| request.apply(&mut host.editor_mut().entry),
                )
            })
            .child(Painted(Self(view, typeface.clone(), visible)));
        let field = if visible {
            field
                .child(slot)
                .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                    // A right press opens the field's text menu over the line as it stands, keeping the keyboard on the field.
                    let _ = menu.update(cx, |view, cx| {
                        if view.draft().is_none() || view.editor().retired {
                            return;
                        }
                        view.focus_field();
                        window.focus(view.input_focus(window), cx);
                        view.sync_editor();
                        let catalog = view.input_catalog().clone();
                        let editor = view.editor_mut();
                        if editor.entry.marked.is_none() {
                            editor
                                .menu
                                .open(&editor.entry, &catalog, event.position, window, cx);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    });
                })
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    let _ = down.update(cx, |view, cx| {
                        if view.draft().is_none() || view.editor().retired {
                            return;
                        }
                        view.focus_field();
                        window.focus(view.input_focus(window), cx);
                        let at = index(view, event.position.x);
                        let editor = view.editor_mut();
                        match event.click_count {
                            1 if event.modifiers.shift => editor.entry.select_to(at),
                            1 => editor.entry.move_to(at),
                            2 => {
                                let drawn = editor.drawn.borrow();
                                let left = drawn.bounds.map_or(px(0.), |bounds| bounds.left());
                                let x = event.position.x - left + drawn.line.scroll;
                                editor.entry.select_word_under(&drawn.line, x);
                            }
                            _ => editor.entry.select_all(),
                        }
                        cx.notify();
                    });
                })
                .on_mouse_move(move |event, _, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        let _ = moved.update(cx, |view, cx| {
                            if !view.editor().retired
                                && view.draft().is_some()
                                && view.editor().entry.marked.is_none()
                            {
                                let at = index(view, event.position.x);
                                view.editor_mut().entry.select_to(at);
                                cx.notify();
                            }
                        });
                    }
                })
        } else {
            field
        };
        crate::locale_geometry::unmirrored(field)
    }
}

fn index<T: Host>(view: &T, x: Pixels) -> usize {
    let editor = view.editor();
    let drawn = editor.drawn.borrow();
    let x = x - drawn.bounds.map_or(px(0.), |bounds| bounds.left());
    let units = crate::path::field::ime_index(&drawn.line, &editor.entry, x);
    editor.entry.offset_from_utf16(units)
}

impl<T: Host + EntityInputHandler> Leaf for Field<T> {
    type Prepaint = Option<Hitbox>;

    fn layout(&mut self, window: &mut Window, cx: &mut App) -> LayoutId {
        fill_parent(window, cx)
    }

    fn prepaint(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Hitbox> {
        let view = self.0.read(cx);
        let editor = view.editor();
        let entry = &editor.entry;
        let mut drawn = editor.drawn.borrow_mut();
        if drawn.line.run.is_none()
            || drawn.line.revision != entry.revision
            || drawn.font.as_ref() != Some(&self.1.font)
            || drawn.pixels != self.1.body
            || drawn
                .catalog
                .as_ref()
                .is_none_or(|catalog| !std::sync::Arc::ptr_eq(catalog, view.input_catalog()))
        {
            let mut run = window.text_style().to_run(entry.text.len());
            run.font = self.1.font.clone();
            drawn.line.run = Some(Rc::new(GlyphRun::new(window.text_system().layout_line(
                &entry.text,
                self.1.body,
                &[run],
                None,
            ))));
            drawn.line.set_text_direction(&entry.text);
            drawn.line.revision = entry.revision;
            drawn.font = Some(self.1.font.clone());
            drawn.pixels = self.1.body;
            drawn.catalog = Some(view.input_catalog().clone());
        }
        let line = &mut drawn.line;
        let caret = line.entry_caret(entry, entry.cursor());
        let room = (bounds.size.width - px(2.)).max(px(0.));
        if caret - line.scroll > room {
            line.scroll = caret - room;
        } else if caret < line.scroll {
            line.scroll = caret;
        }
        let width = line.run.as_ref().map_or(px(0.), |run| run.line().width);
        line.scroll = line.scroll.min((width - room).max(px(0.))).max(px(0.));
        let mut text = bounds;
        if window.layout_mirrored() {
            text.origin.x += (room - width).max(px(0.));
        }
        drawn.bounds = Some(text);
        self.2
            .then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        hitbox: &mut Option<Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (run, origin, selection, marked, caret, focus, session) = {
            let view = self.0.read(cx);
            let editor = view.editor();
            let entry = &editor.entry;
            let drawn = editor.drawn.borrow();
            let line = &drawn.line;
            let origin = drawn.bounds.unwrap_or(bounds).left() - line.scroll;
            let band_top = bounds.top() + ((bounds.size.height - px(16.)) / 2.).floor();
            let band = |range: &std::ops::Range<usize>, height: Pixels, top: Pixels| {
                let (from, to) = line.entry_span(entry, range);
                Bounds::new(point(origin + from, top), size(to - from, height))
            };
            let owns_input = view.live_input(window);
            let active = owns_input && view.field_shows_focus(window);
            let selection = (active && !entry.selected.is_empty())
                .then(|| band(&entry.selected, px(16.), band_top));
            let marked = entry
                .marked
                .as_ref()
                .filter(|_| active)
                .map(|range| band(range, px(1.), band_top + px(15.)));
            let caret = (active && entry.selected.is_empty()).then(|| {
                Bounds::new(
                    point(
                        origin + line.entry_caret(entry, entry.cursor()) + px(1.),
                        band_top,
                    ),
                    size(px(1.), px(16.)),
                )
            });
            (
                line.run.clone(),
                origin,
                selection,
                marked,
                caret,
                view.input_focus(window).clone(),
                owns_input.then(|| entry.session()).flatten(),
            )
        };
        let ink = window.text_style().color;
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let controls = crate::list::Palette::inherited(&window.text_style(), theme).controls;
        if let Some(hitbox) = hitbox {
            window.set_cursor_style(CursorStyle::IBeam, hitbox);
        }
        if self.2 {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                if let Some(run) = run {
                    let draw = |ink, window: &mut Window| {
                        paint_run(&run, origin, bounds.top(), bounds.size.height, ink, window);
                    };
                    draw(ink, window);
                    if let Some(selection) = selection {
                        crate::path::field::paint_selection(selection, &controls, window, draw);
                    }
                }
                if let Some(marked) = marked {
                    window.paint_quad(fill(marked, ink));
                }
                if let Some(caret) = caret {
                    window.paint_quad(fill(caret, ink));
                }
            });
        }
        if let Some(session) = session {
            window.handle_input(
                &focus,
                SessionInput::new(bounds, &self.0, session, focus.clone()),
                cx,
            );
        }
        let view = self.0.read(cx);
        let mut drawn = view.editor().drawn.borrow_mut();
        drawn.line.registered = session;
        #[cfg(test)]
        {
            drawn.marked = marked.filter(|_| self.2);
            drawn.selection = selection.filter(|_| self.2);
            drawn.caret = caret.filter(|_| self.2);
        }
    }
}
