//! The unframed strip's volume slider shares its track with the pointer.
use super::{span_bounds, Placed, StripElement};
use crate::accessibility::set_active_descendant;
use gpui::{
    accesskit::{Action, Node},
    A11ySubtreeBuilder, App, Bounds, Pixels, Role, Window,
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

    pub(super) fn paint_volume(
        &self,
        placed: &Placed,
        span: Bounds<Pixels>,
        caption: f32,
        window: &mut Window,
    ) {
        let cache = self.cache.borrow();
        if let (Some(volume), Some(id)) = (&cache.volume, placed.slider) {
            for (action, step) in [
                (Action::Increment, VOLUME_STEP),
                (Action::Decrement, -VOLUME_STEP),
            ] {
                let adjust = volume.adjust.clone();
                window.on_a11y_action(id, action, move |_, _, cx| adjust(step, cx));
            }
        }
        let focused =
            window.is_window_active() && cache.volume.as_ref().is_some_and(|volume| volume.focused);
        let (handle, colors) = appearance(caption, self.ink, focused);
        crate::controls::paint_slider_parts(
            span,
            f32::from(self.view.level) / 100.,
            super::size::TRACK,
            handle,
            self.ink.surface,
            colors,
            window,
        );
    }
}

fn appearance(caption: f32, ink: super::MediaInk, focused: bool) -> (f32, [gpui::Hsla; 3]) {
    let handle = super::geometry::handle(caption);
    if focused {
        (handle + (4. * caption / 12.).round(), ink.volume.1)
    } else {
        (handle, ink.volume.0)
    }
}

#[test]
fn volume_focus_changes_thumb_size_and_track_luminance() {
    use crate::palette::{color, Theme};
    use flea::theme::ratio;
    let theme = Theme::from_text("background='#1a1b26'\nforeground='#c0caf5'\naccent='#7aa2f7'");
    let ink = super::MediaInk::inherited(&gpui::TextStyle::default(), theme);
    let ground = color(ink.surface).alpha(1.);
    let (unplayed, played) = crate::palette::controls::track(ink.surface, ink.accent_frame);
    for (caption, growth) in [(7., 2.), (12., 4.), (18., 6.)] {
        let (rest, rest_inks) = appearance(caption, ink, false);
        let (focus, focus_inks) = appearance(caption, ink, true);
        assert_eq!(focus - rest, growth);
        assert_eq!(rest_inks[..2], [unplayed, played]);
        assert_eq!(focus_inks[..2], rest_inks[..2]);
        assert!(ratio(color(unplayed), ground) >= 3.);
        assert!(ratio(color(played), ground) >= 3.);
        assert!(ratio(color(focus_inks[2]), ground) >= 7.05);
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
