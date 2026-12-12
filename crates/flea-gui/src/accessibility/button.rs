//! Native button semantics for icon controls. GPUI divs expose selection but
//! have no disabled property. A disabled control contributes one inert node
//! covering its existing hit box, with no focus or activation listener.
use gpui::{
    accesskit::Node, prelude::*, relative, size, App, Bounds, Div, Element, ElementId,
    GlobalElementId, InspectorElementId, LayoutId, Pixels, Position, Role, Stateful, Style, Window,
};

pub(crate) fn button(
    control: Stateful<Div>,
    label: String,
    selected: Option<bool>,
    enabled: bool,
) -> Stateful<Div> {
    if !enabled {
        return control.child(Disabled { label, selected });
    }
    control
        .role(Role::Button)
        .aria_label(label)
        .when_some(selected, |button, selected| button.aria_selected(selected))
}

struct Disabled {
    label: String,
    selected: Option<bool>,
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
        Some("disabled-button".into())
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(Role::Button)
    }

    fn write_a11y_info(&self, node: &mut Node) {
        node.set_label(self.label.as_str());
        node.set_disabled();
        if let Some(selected) = self.selected {
            node.set_selected(selected);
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
            selected: Some(true),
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
