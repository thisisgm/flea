//! Typing in the listing, search strip or filter keeps the pane's keyboard
//! focus. Report the editor as that pane's active descendant.
use super::text;
use crate::{
    state::Shell,
    strips::query_input::{QueryInput, Route},
};
use gpui::{div, prelude::*, App, Bounds, Context, Div, Entity, Pixels, Stateful, Window};

pub(crate) fn slot(
    generation: u64,
    label: String,
    bounds: Option<Bounds<Pixels>>,
) -> Stateful<Div> {
    let field = div()
        .id(("active-entry", generation))
        .absolute()
        .aria_active_descendant()
        .aria_label(label);
    if let Some(area) = bounds {
        field
            .left(area.left())
            .top(area.top())
            .w(area.size.width)
            .h(area.size.height)
    } else {
        field.size_full()
    }
}

pub(crate) fn query<R: Route>(
    input: &Entity<QueryInput<R>>,
    owner: &R::Owner,
    label: String,
    window: &Window,
    cx: &App,
) -> Option<Stateful<Div>> {
    let view = input.read(cx);
    if !R::focused(owner, view.side, window, cx) || !R::owns(owner, view.side, &view.entry) {
        return None;
    }
    let entry = view.entry.borrow();
    if entry.session() != Some(view.generation) {
        return None;
    }
    Some(text::bind(
        slot(entry.generation, label, view.bounds.get()),
        &entry,
        input,
        |input, request, cx| {
            if !request.apply(&mut input.entry.borrow_mut()) {
                return false;
            }
            if request.selecting() {
                input.redraw(cx);
            }
            true
        },
    ))
}

impl Shell {
    pub(crate) fn accessible_line(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !window.is_a11y_active() || !self.focus.is_focused(window) {
            return None;
        }
        // These dialogs are painted in a deferred layer, outside the focused
        // shell's subtree. Expose their live line under its keyboard owner.
        if self.dialog_showing() {
            return self.accessible_dialog(window, cx);
        }
        let locale = &self.locale.catalog;
        if let Some(edit) = self
            .rename
            .edit
            .as_ref()
            .filter(|edit| edit.pending.is_none())
        {
            let field = slot(
                edit.entry.generation,
                locale.tr("keys.action.rename"),
                edit.line.frame,
            );
            return Some(text::bind(
                field,
                &edit.entry,
                &cx.entity(),
                |shell, request, _| {
                    shell
                        .rename
                        .edit
                        .as_mut()
                        .is_some_and(|edit| request.apply(&mut edit.entry))
                },
            ));
        }
        let pane = self.panes[self.focus_side].as_ref()?;
        if let Some(field) = pane
            .search
            .input
            .as_ref()
            .and_then(|input| query(input, self, locale.tr("keys.action.search"), window, cx))
        {
            return Some(field);
        }
        if let Some(crate::g2::listing_filter::strip::StripInput::Jump(input)) =
            pane.jump.strip.borrow().input.as_ref()
            && let Some(field) = query(input, self, locale.tr("keys.action.jumpTo"), window, cx)
        {
            return Some(field);
        }
        let strip = pane.filter.strip.borrow();
        let Some(crate::g2::listing_filter::strip::StripInput::Filter(input)) =
            strip.input.as_ref()
        else {
            return None;
        };
        query(input, self, locale.tr("keys.action.filter"), window, cx)
    }
}
