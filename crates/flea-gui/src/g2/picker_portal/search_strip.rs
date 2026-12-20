//! The main Find strip and platform input adapter mounted in the chooser.
use super::Picker;
use crate::{
    g2::file_search::{strip, Search},
    path::entry::Entry,
    strips::query_input::{self, QueryInput},
};
use gpui::{div, prelude::*, App, Context, MouseButton, Render, WeakEntity, Window};
use std::{cell::RefCell, rc::Rc};

pub(super) enum Route {}

pub(super) type Input = QueryInput<Route>;

impl query_input::Route for Route {
    type Owner = Picker;

    fn focused(picker: &Picker, _: usize, window: &Window, _: &App) -> bool {
        !picker.answered()
            && !picker.folder_busy()
            && picker.chrome.menu_view.is_none()
            && picker.focus.is_focused(window)
    }

    fn owns(picker: &Picker, _: usize, entry: &Rc<RefCell<Entry>>) -> bool {
        picker.search.owner.typing() && Rc::ptr_eq(&picker.search.owner.entry, entry)
    }

    fn commit(
        picker: &mut Picker,
        _: usize,
        generation: u64,
        _: &mut Window,
        cx: &mut Context<Picker>,
    ) {
        picker.search_update(
            None,
            |search, host| search.commit_query(generation, host),
            cx,
        );
    }

    fn menu(
        owner: WeakEntity<Picker>,
        _: usize,
        session: u64,
        bounds: gpui::Bounds<gpui::Pixels>,
        window: &mut Window,
    ) {
        window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Bubble
                && event.button == MouseButton::Right
                && bounds.contains(&event.position)
            {
                let opened = owner.update(cx, |picker, cx| {
                    let current = picker.search.owner.entry.borrow().session();
                    current == Some(session) && picker.open_query_menu(event.position, window, cx)
                });
                if opened.unwrap_or(false) {
                    cx.stop_propagation();
                }
            }
        });
    }

    fn redraw(picker: &mut Picker, _: usize, cx: &mut Context<Picker>) {
        picker.refresh_search_strip(cx);
    }
}

pub(super) struct Strip(WeakEntity<Picker>);

impl Render for Strip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(picker) = self.0.upgrade() else {
            return div();
        };
        let owner = picker.read(cx);
        let state = owner.search.strip.clone();
        let face = crate::list::Typeface::for_window(window, cx);
        let height = crate::list::Metrics::for_typeface(&face).header;
        state.borrow_mut().typeface = face;
        let words = Rc::new(owner.search.owner.words(
            &owner.locale.catalog,
            &owner.search.owner.session.from,
            &owner.browse.home,
            false,
        ));
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let palette = strip::Palette::from_list(&crate::list::Palette::inherited(
            &window.text_style(),
            theme,
        ));
        let element = strip::StripElement::new(words, palette, state.clone()).in_picker();
        let element = if let Some(input) = &owner.search.input {
            element
                .with_input(input.clone(), owner.focus.clone())
                .into_any_element()
        } else {
            element.into_any_element()
        };
        let field = div()
            .debug_selector(|| "picker-search-strip".into())
            .flex_none()
            .w_full()
            .h(gpui::px(height))
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let actions = {
                    let state = state.borrow();
                    state
                        .bounds
                        .zip(state.prepared.as_ref())
                        .map(|(bounds, prepared)| {
                            let x = f32::from(event.position.x - bounds.left());
                            let boxes = prepared.boxes;
                            (
                                x >= boxes.scope_x && x < boxes.scope_x + boxes.scope_w,
                                x >= boxes.way_x,
                            )
                        })
                };
                picker.update(cx, |picker, cx| {
                    window.focus(&picker.focus, cx);
                    match actions {
                        Some((_, true)) => {
                            picker.search_exit(cx);
                        }
                        Some((true, _)) => picker.search_update(None, Search::click_scope, cx),
                        _ => {}
                    }
                });
                cx.stop_propagation();
            })
            .child(element);
        div()
            .flex_none()
            .w_full()
            .p(gpui::px(5.))
            .bg(palette.surface)
            .child(field)
    }
}

impl Picker {
    pub(super) fn refresh_search_strip(&mut self, cx: &mut Context<Self>) {
        let entry = self.search.owner.entry.clone();
        let generation = entry.borrow().session();
        self.search.input = generation.map(|generation| {
            if let Some(input) = &self.search.input
                && input.read(cx).generation == generation
            {
                return input.clone();
            }
            let strip = self.search.strip.borrow();
            let input = Input::new(
                cx.weak_entity(),
                0,
                generation,
                entry,
                strip.edit.line.clone(),
                strip.edit.input_bounds.clone(),
            );
            cx.new(|_| input)
        });
        let strip = self.search.owner.active().then(|| {
            let picker = cx.weak_entity();
            self.search
                .view
                .get_or_insert_with(|| cx.new(|_| Strip(picker)))
                .clone()
        });
        if let Some(strip) = &strip {
            strip.update(cx, |_, cx| cx.notify());
        }
        let owner = &self.search.owner;
        let view = self.browse.listing.read(cx);
        let held = view.listing().held();
        let query = owner.session.query.clone();
        let base = view.listing().search_base();
        let search_feedback = base.is_some() && owner.active();
        let blocks = base.and_then(|root| {
            owner.matches.blocks(
                held.listing,
                held.total,
                held.start,
                &held.rows,
                &crate::g2::file_search::matches::Place {
                    root,
                    home: &self.browse.home,
                    scope: owner.session.scope,
                },
            )
        });
        let running = owner.session.running;
        let status = (owner.session.live()
            && self.search.landed == Some(owner.session.r#gen)
            && owner.session.answered == owner.session.r#gen
            && held.total == 0)
            .then(|| Search::status(owner, &self.locale.catalog).0);
        self.browse.listing.update(cx, |view, cx| {
            view.set_search_presentation(
                strip.map(gpui::AnyView::from),
                search_feedback,
                query,
                blocks,
                status,
                running,
            );
            cx.notify();
        });
        cx.notify();
    }
}
