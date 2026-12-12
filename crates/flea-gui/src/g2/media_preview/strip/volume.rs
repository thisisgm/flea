//! The unframed strip's volume slider shares its track with the pointer.
use super::{span_bounds, Placed, StripElement};
use crate::accessibility::set_active_descendant;
use gpui::{
    accesskit::{Action, Node},
    outline, A11ySubtreeBuilder, App, BorderStyle, Role, Window,
};
use std::rc::Rc;

pub(crate) const VOLUME_STEP: i32 = 5;

pub(crate) type AdjustVolume = Rc<dyn Fn(i32, &mut App)>;

pub(crate) struct VolumeControl {
    pub generation: u64,
    pub focused: bool,
    pub adjust: AdjustVolume,
}

fn slider(level: u8) -> Node {
    let mut node = Node::new(Role::Slider);
    node.set_label("Volume");
    node.set_min_numeric_value(0.);
    node.set_max_numeric_value(100.);
    node.set_numeric_value(f64::from(level));
    node.set_numeric_value_step(f64::from(VOLUME_STEP));
    node.add_action(Action::Increment);
    node.add_action(Action::Decrement);
    node
}

impl StripElement {
    pub(super) fn has_slider(&self) -> bool {
        !self.view.framed && self.cache.borrow().volume.is_some()
    }

    pub(super) fn volume_node(&self, placed: &mut Placed, builder: &mut A11ySubtreeBuilder) {
        let cache = self.cache.borrow();
        let (Some(volume), Some(span)) = (&cache.volume, placed.layout.volume) else {
            return;
        };
        let id = builder.synthetic_node_id("volume");
        placed.slider = placed.viewport.push(
            builder,
            id,
            span_bounds(span, placed.content),
            slider(self.view.level),
            None,
        );
        set_active_descendant(builder.parent_node(), placed.slider, volume.focused);
    }

    pub(super) fn volume_focus(&self, placed: &Placed, window: &mut Window) {
        let cache = self.cache.borrow();
        let (Some(volume), Some(span)) = (&cache.volume, placed.layout.volume) else {
            return;
        };
        if volume.focused {
            window.paint_quad(outline(
                span_bounds(span, placed.content),
                self.ink.foreground,
                BorderStyle::Solid,
            ));
        }
        if let Some(id) = placed.slider {
            for (action, step) in [
                (Action::Increment, VOLUME_STEP),
                (Action::Decrement, -VOLUME_STEP),
            ] {
                let adjust = volume.adjust.clone();
                window.on_a11y_action(id, action, move |_, _, cx| adjust(step, cx));
            }
        }
    }
}

#[test]
fn volume_slider_exposes_its_name_level_range_and_adjustments() {
    let node = slider(35);
    assert_eq!(node.role(), Role::Slider);
    assert_eq!(node.label(), Some("Volume"));
    assert_eq!(node.numeric_value(), Some(35.));
    assert_eq!(node.min_numeric_value(), Some(0.));
    assert_eq!(node.max_numeric_value(), Some(100.));
    assert_eq!(node.numeric_value_step(), Some(5.));
    assert!(node.supports_action(Action::Increment));
    assert!(node.supports_action(Action::Decrement));
}
