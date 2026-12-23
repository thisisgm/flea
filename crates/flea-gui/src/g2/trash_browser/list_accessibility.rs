//! Trash list accessibility: exposes each painted trashed row as a clickable ListItem.
use super::{list::ListPaint, list::TrashList, pane::TrashPane};
use crate::{
    accessibility::{listing::row_node, set_active_descendant, Viewport},
    leaf::Leaf,
};
use gpui::{
    point, px, size, A11ySubtreeBuilder, App, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Role, WeakEntity, Window,
};
use std::{cell::RefCell, rc::Rc};

pub(super) struct AccessibleList {
    list: TrashList,
    pane: WeakEntity<TrashPane>,
    label: String,
}

impl AccessibleList {
    pub(super) fn new(
        paint: Rc<RefCell<ListPaint>>,
        pane: WeakEntity<TrashPane>,
        label: String,
    ) -> Self {
        Self {
            list: TrashList(paint),
            pane,
            label,
        }
    }
}

impl Element for AccessibleList {
    type RequestLayoutState = ();
    type PrepaintState = Viewport<usize>;

    fn id(&self) -> Option<ElementId> {
        Some("trash-list".into())
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(Role::List)
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        node.set_label(self.label.as_str());
        node.set_multiselectable();
    }

    fn a11y_synthetic_children(
        &mut self,
        viewport: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        let state = self.list.0.borrow();
        let origin = viewport.bounds.origin;
        let width = viewport.bounds.size.width;
        let row_h = state.board.row_h;
        for &index in &state.painted {
            let Some(line) = state.line(index) else {
                continue;
            };
            let top = origin.y + px(index as f32 * row_h - state.scroll_y);
            let bounds = Bounds::new(point(origin.x, top), size(width, px(row_h)));
            let current = index == state.cursor;
            let mut node = row_node(&line.name, line.marked, current, true);
            let desc =
                crate::accessibility::join_parts([line.location.as_str(), line.deleted.as_str()]);
            if !desc.is_empty() {
                node.set_description(desc);
            }
            let id = builder.synthetic_node_id(("trash-row", index, &line.name));
            let pushed = viewport.push(builder, id, bounds, node, Some(index));
            let focused = current && state.edge && !state.away;
            set_active_descendant(builder.parent_node(), pushed, focused);
        }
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
    ) -> (LayoutId, ()) {
        (self.list.layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.list.prepaint(bounds, window, cx);
        Viewport::new(bounds, window)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        viewport: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let pane = self.pane.clone();
        viewport.register(window, move |index, window, cx| {
            let _ = pane.update(cx, |pane, cx| {
                window.focus(&pane.focus, cx);
                pane.click_row(*index, false, cx);
            });
        });
        self.list.paint(bounds, &mut (), window, cx);
    }
}

#[cfg(test)]
#[test]
fn trash_accessible_list_exposes_list_role_and_label() {
    let palette = crate::list::Palette::inherited(
        &gpui::TextStyle::default(),
        crate::palette::Theme::default(),
    );
    let paint = Rc::new(RefCell::new(ListPaint::new(
        crate::list::Typeface::omarchy_default().font,
        super::board::Board::default(),
        super::ink::Ink::from_palette(&palette, gpui::Hsla::default(), px(0.)),
    )));
    let list = AccessibleList {
        list: TrashList(paint),
        pane: gpui::WeakEntity::new_invalid(),
        label: "Trash".into(),
    };
    assert_eq!(list.id(), Some("trash-list".into()));
    assert_eq!(list.a11y_role(), Some(Role::List));
    let mut node = gpui::accesskit::Node::new(Role::List);
    list.write_a11y_info(&mut node);
    assert_eq!(node.label(), Some("Trash"));
    assert!(node.is_multiselectable());
}
