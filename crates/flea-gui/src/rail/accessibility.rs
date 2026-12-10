//! The rail exposes the same rows the viewport laid out and activates them through the producer.
use super::*;
use crate::{
    accessibility::{set_active_descendant, Viewport},
    g2::rail_places::producer::Producer,
};
use flea::ui_logic_rail_places::rail::{Group, Identity, Kind};
use gpui::{
    accesskit::{Action, AriaCurrent, Node},
    A11ySubtreeBuilder, Context, Role,
};

pub struct Control {
    bounds: Bounds<Pixels>,
    node: Node,
    target: Target,
    focused: bool,
}

#[cfg_attr(test, derive(Clone))]
pub struct Target {
    index: usize,
    identity: Identity,
}

#[derive(Hash)]
enum Key<'a> {
    Favourite(String),
    Place(Group, Kind, &'a str),
}

impl Target {
    fn key(&self) -> Key<'_> {
        match &self.identity {
            Identity::Favourite(record) => Key::Favourite(flea::jsondoc::render_compact(record)),
            Identity::Place(group, kind, key) => Key::Place(*group, *kind, key),
        }
    }

    fn press(&self, producer: &mut Producer, cx: &mut Context<Producer>) {
        if producer
            .entry_at(self.index)
            .is_some_and(|entry| !entry.invalid_record() && entry.identity() == self.identity)
        {
            producer.cancel_rename(cx);
            producer.activate(self.index, cx);
        }
    }
}

impl RailElement {
    pub(super) fn accessible_controls(&self, cx: &App) -> (String, Vec<Control>) {
        let producer = self.producer.read(cx);
        let laid = self.laid.borrow();
        let model = self.model.borrow();
        (
            producer.catalog.tr("places.heading.places"),
            controls(&laid, &model, producer),
        )
    }

    pub(super) fn accessible_rows(
        &self,
        viewport: &mut Viewport<Target>,
        controls: &mut Vec<Control>,
        builder: &mut A11ySubtreeBuilder,
    ) {
        for Control {
            bounds,
            node,
            target,
            focused,
        } in controls.drain(..)
        {
            let id = builder.synthetic_node_id((target.index, target.key()));
            let click = node.supports_action(Action::Click).then_some(target);
            let id = viewport.push(builder, id, bounds, node, click);
            set_active_descendant(builder.parent_node(), id, focused);
        }
    }

    pub(super) fn accessible_actions(&self, viewport: &mut Viewport<Target>, window: &mut Window) {
        viewport.register(window, self.accessible_action());
    }

    fn accessible_action(&self) -> impl Fn(&Target, &mut Window, &mut App) + Clone + 'static {
        let producer = self.producer.downgrade();
        move |target, _, cx| {
            let Some(producer) = producer.upgrade() else {
                return;
            };
            let view = producer.read(cx);
            let allowed = view
                .a11y_owner
                .as_ref()
                .and_then(gpui::WeakEntity::upgrade)
                .is_some_and(|shell| shell.read(cx).rail_a11y_allowed(&producer, view.side, cx));
            if allowed {
                producer.update(cx, |producer, cx| target.press(producer, cx));
            }
        }
    }
}

fn controls(laid: &Laid, model: &RowsModel, producer: &Producer) -> Vec<Control> {
    laid.rows
        .iter()
        .filter_map(|row| {
            let entry = producer.entry_at(row.index)?;
            Some(Control {
                bounds: box_of(row.rect),
                node: row_node(row, model, !entry.invalid_record()),
                target: Target {
                    index: row.index,
                    identity: entry.identity(),
                },
                focused: model.focused && !model.pointer_focus && model.cursor == Some(row.index),
            })
        })
        .collect()
}

fn row_node(row: &LaidRow, model: &RowsModel, enabled: bool) -> Node {
    let mut node = Node::new(Role::Button);
    node.set_label(row.label.as_str());
    let current = model.lit == Some(row.index);
    node.set_selected(current);
    if current {
        node.set_aria_current(AriaCurrent::Location);
    }
    if enabled {
        node.add_action(Action::Click);
    } else {
        node.set_disabled();
    }
    node
}

#[cfg(test)]
#[path = "accessibility_tests.rs"]
mod tests;
