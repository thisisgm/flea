//! Menu accessibility follows the live card and shares its validated pointer choice.
use super::{ink, paint, Menu, MenuInk, Part};
use crate::{
    accessibility::{set_active_descendant, Viewport},
    state::Shell,
};
use gpui::{
    accesskit::{Action, HasPopup, Node, Toggled},
    point, px, size, A11ySubtreeBuilder, App, Bounds, Context, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Role, Window,
};
use std::{cell::RefCell, rc::Rc};

#[cfg(test)]
#[path = "accessibility_tests.rs"]
mod tests;

type Card = crate::g2::context_menus::menu::Card;

pub(in crate::g2::context_menus) type ClickOwner = Rc<dyn Fn(&Choice, &mut Window, &mut App)>;

pub(super) struct Surface {
    pub(super) menu: Rc<RefCell<Menu>>,
    pub(super) owner: Option<ClickOwner>,
    pub(super) radius: Pixels,
    pub(super) part: Part,
}

pub(in crate::g2::context_menus) struct Choice {
    part: Part,
    card: u64,
    index: usize,
    id: flea::ui_logic_context_menus::entry::Id,
    action: flea::ui_logic_context_menus::entry::Id,
    label: String,
}

impl Part {
    fn card(self, menu: &Menu) -> Option<&Card> {
        match self {
            Self::Card => menu.card.as_ref(),
            Self::Flyout => menu.flyout.as_ref().map(|flyout| &flyout.card),
        }
    }
}

impl Element for Surface {
    type RequestLayoutState = ();
    type PrepaintState = (MenuInk, Viewport<Choice>);

    fn id(&self) -> Option<ElementId> {
        self.owner.as_ref()?;
        self.part.card(&self.menu.borrow())?;
        Some(("context-menu", usize::from(self.part == Part::Flyout)).into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(Role::Menu)
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (crate::accessibility::fill_layout(window, cx), ())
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
        let viewport = self.part.card(&self.menu.borrow()).map_or(bounds, |card| {
            let frame = card.frame;
            Bounds::new(
                bounds.origin + point(px(frame.x), px(frame.y + card.built.metrics.pad as f32)),
                size(px(frame.w), px(card.view_h as f32)),
            )
        });
        (ink(window, cx), Viewport::new(viewport, window))
    }

    fn a11y_synthetic_children(
        &mut self,
        (_, viewport): &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        let menu = self.menu.borrow();
        let Some(card) = self.part.card(&menu) else {
            return;
        };
        let viewport_origin = viewport.bounds.origin;
        let metrics = card.built.metrics;
        let mut top = -card.content_y;
        for (index, (entry, line)) in card.entries.iter().zip(&card.built.lines).enumerate() {
            let height = metrics.height(entry);
            let y = top;
            top += height;
            let Some(label) = line.label.as_ref().filter(|_| !entry.separator) else {
                continue;
            };
            if y + height <= 0 || y >= card.view_h {
                continue;
            }
            let expanded = self.part == Part::Card
                && menu
                    .flyout
                    .as_ref()
                    .is_some_and(|flyout| flyout.parent == Some(index));
            let node = item_node(entry, label.text.as_str(), expanded);
            let enabled = entry.steppable();
            let target = enabled.then(|| Choice::new(self.part, card, index, &label.text));
            let id = builder.synthetic_node_id((card.access_id, &entry.action, &entry.id, index));
            let row = Bounds::new(
                viewport_origin + point(px(1.), px(y as f32)),
                size(px(card.frame.w - 2.), px(height as f32)),
            );
            let child = viewport.push(builder, id, row, node, target);
            let focused = card.cursor == Some(index)
                && (self.part == Part::Flyout || menu.keyboard_flyout().is_none());
            set_active_descendant(builder.parent_node(), child, focused);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (ink, viewport): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(owner) = self.owner.clone() {
            viewport.register(window, move |choice, window, cx| {
                owner(choice, window, cx);
            });
        }
        paint(
            &self.menu,
            self.part,
            self.radius,
            ink,
            bounds.origin,
            window,
            cx,
        );
    }
}

fn item_node(
    entry: &flea::ui_logic_context_menus::entry::Entry,
    label: &str,
    expanded: bool,
) -> Node {
    let mut node = Node::new(Role::MenuItem);
    node.set_label(label);
    if let Some(tag_state) = entry.tag_state {
        use flea::ui_logic_rail_places::tags::State;
        node.set_toggled(match tag_state {
            State::Applied => Toggled::True,
            State::Mixed => Toggled::Mixed,
            State::Absent => Toggled::False,
        });
    } else if let Some(checked) = entry.check {
        node.set_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        });
    }
    if entry.submenu.is_some() {
        node.set_has_popup(HasPopup::Menu);
        node.set_expanded(expanded);
    }
    if entry.steppable() {
        node.add_action(Action::Click);
    } else {
        node.set_disabled();
    }
    node
}

impl Choice {
    pub(super) fn new(part: Part, card: &Card, index: usize, label: &str) -> Self {
        let entry = &card.entries[index];
        Self {
            part,
            card: card.access_id,
            index,
            id: entry.id.clone(),
            action: entry.action.clone(),
            label: label.to_owned(),
        }
    }

    pub(super) fn point(&self, menu: &Menu) -> Option<(f32, f32)> {
        let card = self.part.card(menu)?;
        let entry = card.entries.get(self.index)?;
        let label = card.built.lines.get(self.index)?.label.as_ref()?;
        if self.card != card.access_id
            || !entry.steppable()
            || entry.id != self.id
            || entry.action != self.action
            || label.text != self.label
        {
            return None;
        }
        let top = card.row_screen_top(self.index);
        let view_top = card.frame.y + card.built.metrics.pad as f32;
        let visible_top = top.max(view_top);
        let visible_end =
            (top + card.built.metrics.height(entry) as f32).min(view_top + card.view_h as f32);
        let x = card.frame.x + card.frame.w / 2.;
        let y = (visible_top + visible_end) / 2.;
        if visible_top >= visible_end || card.row_at(x, y) != Some(self.index) {
            return None;
        }
        if self.part == Part::Card
            && menu.flyout.as_ref().is_some_and(|flyout| {
                let frame = flyout.card.frame;
                x >= frame.x && x < frame.x + frame.w && y >= frame.y && y < frame.y + frame.h
            })
        {
            return None;
        }
        Some((x, y))
    }
}

impl Shell {
    pub(super) fn menu_a11y_click(
        &mut self,
        choice: &Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.lifecycle.phase() != crate::window::lifecycle::Phase::Open
            || self.menu.presentation.at.is_some()
            || !self.menu_opened()
        {
            return;
        }
        let point = choice.point(&self.menu.menu.borrow());
        if let Some((x, y)) = point {
            self.menu_click_at(x, y, window, cx);
        }
    }
}
