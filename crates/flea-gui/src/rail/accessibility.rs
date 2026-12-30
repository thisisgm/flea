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

/// One pass over the sections, taking each heading and row the viewport laid out as its section comes up.
fn controls(laid: &Laid, model: &RowsModel, producer: &Producer) -> Vec<Control> {
    let mut controls = Vec::with_capacity(laid.rows.len() + 1);
    let keyboard = model.focused && !model.pointer_focus;
    let mut headers = laid.headers.iter().peekable();
    let mut rows = laid.rows.iter().peekable();
    let mut end = 0;
    for (at, section) in producer.sections.iter().enumerate() {
        #[cfg(test)]
        crate::g2::rail_places::producer::disclosure::look();
        let first = end;
        end += section.rows.len();
        while let Some(header) = headers.next_if(|header| header.section <= at) {
            #[cfg(test)]
            crate::g2::rail_places::producer::disclosure::look();
            if !header.visible {
                continue;
            }
            controls.extend(heading_control(header, model, producer, keyboard));
            if let Some(bounds) = header.add.and_then(|add| add_bounds(add, model)) {
                let mut node = Node::new(Role::Button);
                node.set_label(producer.catalog.tr("network.title"));
                node.add_action(Action::Click);
                controls.push(Control {
                    bounds,
                    node,
                    target: Target::AddShare,
                    focused: false,
                });
            }
        }
        while let Some(row) = rows.next_if(|row| row.index < end) {
            #[cfg(test)]
            crate::g2::rail_places::producer::disclosure::look();
            let Some(entry) = row.index.checked_sub(first).map(|at| &section.rows[at]) else {
                continue;
            };
            controls.push(Control {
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
                focused: keyboard && model.cursor == Some(row.index),
            });
        }
    }
    controls
}

fn heading_control(
    header: &LaidHeader,
    model: &RowsModel,
    producer: &Producer,
    keyboard: bool,
) -> Option<Control> {
    let bounds = box_of(header.hit);
    if !producer.expandable(header.section) || model.cover.hides(bounds) {
        return None;
    }
    let mut node = Node::new(Role::Button);
    node.set_label(header.text.as_str());
    node.set_expanded(!model.sections[header.section].rows.is_empty());
    node.add_action(Action::Click);
    Some(Control {
        bounds,
        node,
        target: Target::Heading(header.section, header.text.clone()),
        focused: keyboard && model.heading_cursor == Some(header.section),
    })
}

fn add_control(laid: &Laid, model: &RowsModel) -> Option<Bounds<Pixels>> {
    let add = laid.headers.iter().find_map(|header| header.add)?;
    add_bounds(add, model)
}

fn add_bounds(add: Rect, model: &RowsModel) -> Option<Bounds<Pixels>> {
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
    let state = if let Some(mounted) = row.mounted {
        Some(catalog.tr(if mounted {
            "device.state.mounted"
        } else {
            "device.state.unmounted"
        }))
    } else if let Some(active) = square {
        let key = match (group, active) {
            (Group::Plugin, true) => "tailnet.state.online",
            (Group::Plugin, false) => "tailnet.state.offline",
            (_, true) => "device.state.mounted",
            (_, false) => "device.state.unmounted",
        };
        Some(catalog.tr(key))
    } else {
        None
    };
    let usage = row
        .usage
        .as_ref()
        .map(|usage| usage.label.as_str())
        .filter(|label| !label.is_empty());
    match (state.as_deref(), usage) {
        (Some(state), Some(usage)) => node.set_description(format!("{state}, {usage}")),
        (Some(state), None) => node.set_description(state),
        (None, Some(usage)) => node.set_description(usage),
        (None, None) => {}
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

#[cfg(test)]
#[path = "accessibility_heading_tests.rs"]
mod heading_tests;

#[cfg(test)]
#[path = "accessibility_refresh_tests.rs"]
mod refresh_tests;
