//! Draw the shared contents blocks over the chooser's ordinary List frame.
use super::view::ListingView;
use crate::{
    g2::file_search::contents::{ContentsElement, ContentsState, Held, Palette},
    list::RowStates,
    row::format::Words,
};
use gpui::{div, prelude::*, AnyElement, AnyView, App, Window};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
pub(super) struct Presentation {
    pub strip: Option<AnyView>,
    pub query: String,
    pub filter_empty: Option<String>,
    blocks: Option<Rc<Held>>,
    state: Option<(Rc<Words>, Rc<RefCell<ContentsState>>)>,
    status: Option<String>,
    running: bool,
}

impl ListingView {
    pub(crate) fn set_search_presentation(
        &mut self,
        strip: Option<AnyView>,
        searching: bool,
        query: String,
        blocks: Option<Held>,
        status: Option<String>,
        running: bool,
    ) {
        self.search.strip = strip;
        self.search.query = query;
        self.search.blocks = blocks.map(Rc::new);
        self.search.status = status;
        self.search.running = running;
        let mut state = self.state.borrow_mut();
        state.view.contents = self.search.blocks.is_some();
        state.view.set_searching(searching);
        if searching || self.shown().is_none() {
            state.view.set_query(&self.search.query);
        }
    }

    pub(super) fn contents_element(&mut self, window: &Window, cx: &App) -> Option<AnyElement> {
        if self.view_mode() != "list" {
            return None;
        }
        let held = self.search.blocks.clone()?;
        let list = self.state.borrow();
        let words = list.view.words.clone();
        if self.search.state.as_ref().is_none_or(|(made, shaped)| {
            !Rc::ptr_eq(made, &words) || shaped.borrow().typeface != list.typeface
        }) {
            let state = ContentsState::new(list.typeface.clone(), (*words).clone());
            self.search.state = Some((words, Rc::new(RefCell::new(state))));
        }
        let state = self.search.state.as_ref()?.1.clone();
        state.borrow_mut().query.clone_from(&self.search.query);
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let palette = Palette::from_list(&crate::list::Palette::inherited(
            &window.text_style(),
            theme,
        ));
        let cursor = self.listing().cursor();
        let rows = RowStates {
            listing: held.listing,
            cursor: Some(cursor),
            focused: self.keyboard_focused(),
            selected: Some(self.selected_indices().into()),
            ..Default::default()
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .size_full()
                .child(
                    ContentsElement::new(held, self.scroll_y(), cursor, palette, state)
                        .with_states(rows),
                )
                .into_any_element(),
        )
    }

    pub(super) fn search_empty(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        let (query, template): (&str, crate::window::search::empty::Headline) =
            if let Some(query) = &self.search.filter_empty {
                (query, crate::g2::listing_filter::present::nothing_matches)
            } else {
                let status = self.search.status.as_ref()?;
                if self.search.running {
                    return Some(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(status.clone())
                            .into_any_element(),
                    );
                }
                (
                    &self.search.query,
                    flea::ui_logic_file_search::nothing_matches,
                )
            };
        let state = self.state.borrow();
        let face = state.typeface.clone();
        let width = if self.view_mode() == "grid" {
            self.grid_state().borrow().bounds.size.width
        } else {
            state.drawn.bounds.size.width
        };
        let hero = crate::window::search::empty::no_match_hero(
            query,
            template,
            &self.i18n,
            face,
            f32::from(width),
            window,
            cx,
        );
        Some(div().absolute().inset_0().child(hero).into_any_element())
    }
}
