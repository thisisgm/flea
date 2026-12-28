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
pub enum Target {
    Heading(usize, String),
    Row { index: usize, identity: Identity },
    AddShare,
}

#[derive(Hash)]
enum Key<'a> {
    Heading(usize, &'a str),
    Favourite(usize, String),
    Place(usize, Group, Kind, &'a str),
    AddShare,
}

impl Target {
    fn key(&self) -> Key<'_> {
        if let Self::Heading(index, text) = self {
            return Key::Heading(*index, text);
        }
        let Self::Row { index, identity } = self else {
            return Key::AddShare;
        };
        match identity {
            Identity::Favourite(record) => {
                Key::Favourite(*index, flea::jsondoc::render_compact(record))
            }
            Identity::Place(group, kind, key) => Key::Place(*index, *group, *kind, key),
        }
    }

    fn press(&self, producer: &mut Producer, cx: &mut Context<Producer>) {
        if let Self::Heading(index, text) = self {
            let visible = producer.laid.borrow().headers.iter().any(|h| {
                h.section == *index
                    && h.text == *text
                    && !producer.model.borrow().cover.hides(box_of(h.hit))
            });
            if visible {
                producer.toggle_heading(*index, cx);
            }
            return;
        }
        let Self::Row { index, identity } = self else {
            let mut model = producer.model.borrow_mut();
            if model.sections.iter().any(|section| section.has_add)
                && add_control(&producer.laid.borrow(), &model).is_some()
            {
                model.add_presses += 1;
                cx.notify();
            }
            return;
        };
        if producer
            .entry_at(*index)
            .is_some_and(|entry| !entry.invalid_record() && entry.identity() == *identity)
        {
            producer.cancel_rename(cx);
            producer.activate(*index, cx);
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
            let id = builder.synthetic_node_id(target.key());
            let click = node.supports_action(Action::Click).then_some(target);
            let id = viewport.push(builder, id, bounds, node, click);
            set_active_descendant(builder.parent_node(), id, focused);
        }
    }

    pub(super) fn accessible_actions(&self, viewport: &mut Viewport<Target>, window: &mut Window) {
        viewport.register(window, self.accessible_action());
    }

    fn accessible_action(
        &self,
    ) -> impl Fn(&Target, &mut Window, &mut App) + Clone + 'static + use<> {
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
    let mut controls: Vec<_> = laid
        .rows
        .iter()
        .filter_map(|row| {
            let entry = producer.entry_at(row.index)?;
            Some(Control {
                bounds: box_of(row.rect),
                node: row_node(
                    row,
                    entry.group,
                    model,
                    !entry.invalid_record(),
                    &producer.catalog,
                ),
                target: Target::Row {
                    index: row.index,
                    identity: entry.identity(),
                },
                focused: model.focused && !model.pointer_focus && model.cursor == Some(row.index),
            })
        })
        .collect();
    for header in &laid.headers {
        let bounds = box_of(header.hit);
        if !producer.expandable(header.section) || model.cover.hides(bounds) {
            continue;
        }
        let mut node = Node::new(Role::Button);
        node.set_label(header.text.as_str());
        node.set_expanded(!model.sections[header.section].rows.is_empty());
        node.add_action(Action::Click);
        let at = controls.partition_point(|control| control.bounds.top() < bounds.top());
        controls.insert(
            at,
            Control {
                bounds,
                node,
                target: Target::Heading(header.section, header.text.clone()),
                focused: model.focused
                    && !model.pointer_focus
                    && model.heading_cursor == Some(header.section),
            },
        );
    }
    if let Some(bounds) = add_control(laid, model) {
        let mut node = Node::new(Role::Button);
        node.set_label(producer.catalog.tr("network.title"));
        node.add_action(Action::Click);
        let at = controls.partition_point(|control| control.bounds.top() < bounds.top());
        controls.insert(
            at,
            Control {
                bounds,
                node,
                target: Target::AddShare,
                focused: false,
            },
        );
    }
    controls
}

fn add_control(laid: &Laid, model: &RowsModel) -> Option<Bounds<Pixels>> {
    let add = laid.headers.iter().find_map(|header| header.add)?;
    (!model.cover.hides(box_of(add))).then(|| box_of(add_hit(add)))
}

fn row_node(
    row: &LaidRow,
    group: Group,
    model: &RowsModel,
    enabled: bool,
    catalog: &flea::i18n::I18n,
) -> Node {
    let mut node = Node::new(Role::Button);
    node.set_label(row.label.as_str());
    let square = match &row.mark {
        RowMark::Square(flea::ui_logic_rail_places::rail::Square::On) => Some(true),
        RowMark::Square(flea::ui_logic_rail_places::rail::Square::Off) => Some(false),
        _ => None,
    };
    if let Some(mounted) = row.mounted {
        node.set_description(catalog.tr(if mounted {
            "device.state.mounted"
        } else {
            "device.state.unmounted"
        }));
    } else if let Some(active) = square {
        let key = match (group, active) {
            (Group::Plugin, true) => "tailnet.state.online",
            (Group::Plugin, false) => "tailnet.state.offline",
            (_, true) => "device.state.mounted",
            (_, false) => "device.state.unmounted",
        };
        node.set_description(catalog.tr(key));
    }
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
