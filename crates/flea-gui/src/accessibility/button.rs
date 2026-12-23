//! A disabled button or checkbox exposes one inert node covering its hit box.
use gpui::{
    accesskit::{Live, Node, Toggled},
    prelude::*,
    relative, size, App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId,
    LayoutId, Pixels, Position, Role, SharedString, Stateful, Style, Window,
};

pub(crate) fn button(
    control: Stateful<Div>,
    label: impl Into<SharedString>,
    selected: Option<bool>,
    enabled: bool,
) -> Stateful<Div> {
    button_described(control, label, "", selected, enabled)
}

pub(crate) fn button_described(
    control: Stateful<Div>,
    label: impl Into<SharedString>,
    description: impl Into<SharedString>,
    selected: Option<bool>,
    enabled: bool,
) -> Stateful<Div> {
    let label = label.into();
    let description = description.into();
    let described = (!description.trim().is_empty()).then_some(description);
    if !enabled {
        return control.child(Inert {
            id: "disabled-control",
            label,
            description: described,
            state: State::Button(selected),
        });
    }
    control
        .role(Role::Button)
        .aria_label(label)
        .when_some(described, |button, description| {
            button.aria_description(description)
        })
        .when_some(selected, |button, selected| button.aria_selected(selected))
}

pub(crate) fn checkbox(
    control: Stateful<Div>,
    label: String,
    value: Toggled,
    enabled: bool,
) -> Stateful<Div> {
    if enabled {
        control
            .role(Role::CheckBox)
            .aria_label(label)
            .aria_toggled(value)
    } else {
        control.child(Inert {
            id: "disabled-control",
            label: label.into(),
            description: None,
            state: State::Check(value),
        })
    }
}

pub(super) fn live_node(id: &'static str, label: SharedString, assertive: bool) -> Inert {
    Inert {
        id,
        label,
        description: None,
        state: State::Live(assertive),
    }
}

enum State {
    Button(Option<bool>),
    Check(Toggled),
    Live(bool),
}

pub(crate) struct Inert {
    id: &'static str,
    label: SharedString,
    description: Option<SharedString>,
    state: State,
}

impl Element for Inert {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        if matches!(self.state, State::Live(_)) && self.label.trim().is_empty() {
            return None;
        }
        Some(self.id.into())
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(match self.state {
            State::Button(_) => Role::Button,
            State::Check(_) => Role::CheckBox,
            State::Live(_) if self.label.trim().is_empty() => return None,
            State::Live(true) => Role::Alert,
            State::Live(false) => Role::Status,
        })
    }

    fn write_a11y_info(&self, node: &mut Node) {
        node.set_label(self.label.as_str());
        if let Some(description) = &self.description {
            node.set_description(description.as_str());
        }
        match self.state {
            State::Button(Some(selected)) => {
                node.set_disabled();
                node.set_selected(selected);
            }
            State::Button(None) => node.set_disabled(),
            State::Check(value) => {
                node.set_disabled();
                node.set_toggled(value);
            }
            State::Live(assertive) => {
                node.set_live(if assertive {
                    Live::Assertive
                } else {
                    Live::Polite
                });
                node.set_live_atomic();
            }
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
        let style = Style {
            position: Position::Absolute,
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{accesskit::Action, div};

    #[test]
    fn disabled_button_reports_state_without_advertising_activation() {
        let disabled = Inert {
            id: "disabled-control",
            label: "List".into(),
            description: Some("View mode".into()),
            state: State::Button(Some(true)),
        };
        let mut node = Node::new(disabled.a11y_role().unwrap());
        disabled.write_a11y_info(&mut node);
        assert_eq!(node.role(), Role::Button);
        assert_eq!(node.label(), Some("List"));
        assert_eq!(node.description(), Some("View mode"));
        assert_eq!(node.is_selected(), Some(true));
        assert!(node.is_disabled());
        assert!(!node.supports_action(Action::Click));
        assert!(!node.supports_action(Action::Focus));
    }

    #[test]
    fn disabled_checkbox_keeps_its_value_without_an_activation_action() {
        let disabled = Inert {
            id: "disabled-control",
            label: "Updates".into(),
            description: None,
            state: State::Check(Toggled::True),
        };
        let mut node = Node::new(disabled.a11y_role().unwrap());
        disabled.write_a11y_info(&mut node);
        assert_eq!(node.role(), Role::CheckBox);
        assert_eq!(node.toggled(), Some(Toggled::True));
        assert_eq!(node.label(), Some("Updates"));
        assert!(!node.supports_action(Action::Focus));
        assert!(node.is_disabled());
        assert!(!node.supports_action(Action::Click));
    }

    #[test]
    fn enabled_button_preserves_click_and_only_choices_report_selection() {
        for selected in [None, Some(false), Some(true)] {
            let control = button(div().id("test"), "Grid", selected, true).on_click(|_, _, _| {});
            let mut node = Node::new(control.a11y_role().unwrap());
            control.write_a11y_info(&mut node);
            assert_eq!(node.role(), Role::Button);
            assert_eq!(node.label(), Some("Grid"));
            assert_eq!(node.is_selected(), selected);
            assert!(!node.is_disabled());
            assert!(node.supports_action(Action::Click));
        }
    }
}
