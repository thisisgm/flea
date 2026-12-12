//! Native button and checkbox semantics. GPUI divs expose selection but
//! have no disabled property. A disabled control contributes one inert node
//! covering its existing hit box, with no focus or activation listener.
use gpui::{
    accesskit::{Node, Toggled},
    prelude::*,
    relative, size, App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId,
    LayoutId, Pixels, Position, Role, Stateful, Style, Window,
};

pub(crate) fn button(
    control: Stateful<Div>,
    label: String,
    selected: Option<bool>,
    enabled: bool,
) -> Stateful<Div> {
    if !enabled {
        return control.child(Disabled {
            label,
            state: State::Button(selected),
        });
    }
    control
        .role(Role::Button)
        .aria_label(label)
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
        control.child(Disabled {
            label,
            state: State::Check(value),
        })
    }
}

enum State {
    Button(Option<bool>),
    Check(Toggled),
}

struct Disabled {
    label: String,
    state: State,
}

impl IntoElement for Disabled {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Disabled {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some("disabled-control".into())
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(match self.state {
            State::Button(_) => Role::Button,
            State::Check(_) => Role::CheckBox,
        })
    }

    fn write_a11y_info(&self, node: &mut Node) {
        node.set_label(self.label.as_str());
        node.set_disabled();
        match self.state {
            State::Button(Some(selected)) => node.set_selected(selected),
            State::Button(None) => (),
            State::Check(value) => node.set_toggled(value),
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
        let disabled = Disabled {
            label: "List".into(),
            state: State::Button(Some(true)),
        };
        let mut node = Node::new(disabled.a11y_role().unwrap());
        disabled.write_a11y_info(&mut node);
        assert_eq!(node.role(), Role::Button);
        assert_eq!(node.label(), Some("List"));
        assert_eq!(node.is_selected(), Some(true));
        assert!(node.is_disabled());
        assert!(!node.supports_action(Action::Click));
        assert!(!node.supports_action(Action::Focus));
    }

    #[test]
    fn disabled_checkbox_keeps_its_value_without_an_activation_action() {
        let disabled = Disabled {
            label: "Updates".into(),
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
            let control =
                button(div().id("test"), "Grid".into(), selected, true).on_click(|_, _, _| {});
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
