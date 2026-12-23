//! The media strip's accessible transport controls: play/pause, seek, mute and volume.
use super::{span_bounds, Placed, StripElement, StripInput};
use crate::accessibility::set_active_descendant;
use flea::i18n::I18n;
use gpui::{
    accesskit::{Action, Node, NodeId},
    A11ySubtreeBuilder, App, Bounds, Pixels, Role, SharedString, Window,
};
use std::rc::Rc;

pub(crate) const VOLUME_STEP: i32 = 5;
const SEEK_STEP_MS: i64 = 5_000;

pub(crate) type AdjustVolume = Rc<dyn Fn(i32, &mut App)>;
type MediaAction = Box<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct VolumeControl {
    pub generation: u64,
    pub focused: bool,
    pub adjust: AdjustVolume,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StripLabels {
    pub play: SharedString,
    pub pause: SharedString,
    pub seek: SharedString,
    pub mute: SharedString,
    pub unmute: SharedString,
    pub volume: SharedString,
}

impl Default for StripLabels {
    fn default() -> Self {
        Self {
            play: SharedString::new_static("Play"),
            pause: SharedString::new_static("Pause"),
            seek: SharedString::new_static("Seek"),
            mute: SharedString::new_static("Mute"),
            unmute: SharedString::new_static("Unmute"),
            volume: SharedString::new_static("Volume"),
        }
    }
}

impl StripLabels {
    pub fn from_catalog(catalog: &I18n) -> Self {
        Self {
            play: catalog.tr("media.play").into(),
            pause: catalog.tr("media.pause").into(),
            seek: catalog.tr("media.seek").into(),
            mute: catalog.tr("keys.action.mute").into(),
            unmute: catalog.tr("media.unmute").into(),
            volume: catalog.tr("media.volume").into(),
        }
    }
}

#[derive(Default)]
pub(super) struct Nodes {
    play: Option<NodeId>,
    seek: Option<NodeId>,
    mute: Option<NodeId>,
    volume: Option<NodeId>,
}

fn play_node(playing: bool, labels: &StripLabels) -> Node {
    let mut node = Node::new(Role::Button);
    node.set_label(if playing {
        labels.pause.as_ref()
    } else {
        labels.play.as_ref()
    });
    node.add_action(Action::Click);
    node
}

fn seek_node(position: i64, duration: i64, labels: &StripLabels) -> Node {
    let mut node = Node::new(Role::Slider);
    node.set_label(labels.seek.as_ref());
    node.set_min_numeric_value(0.);
    let max = duration.max(0) as f64;
    node.set_max_numeric_value(max);
    node.set_numeric_value((position.max(0) as f64).min(max));
    node.set_numeric_value_step(SEEK_STEP_MS as f64);
    if duration > 0 {
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
    }
    node
}

fn mute_node(muted: bool, labels: &StripLabels) -> Node {
    let mut node = Node::new(Role::Button);
    node.set_label(if muted {
        labels.unmute.as_ref()
    } else {
        labels.mute.as_ref()
    });
    node.add_action(Action::Click);
    node
}

fn slider(level: u8, label: &str) -> Node {
    let mut node = Node::new(Role::Slider);
    node.set_label(label);
    node.set_min_numeric_value(0.);
    node.set_max_numeric_value(100.);
    node.set_numeric_value(f64::from(level));
    node.set_numeric_value_step(f64::from(VOLUME_STEP));
    node.add_action(Action::Increment);
    node.add_action(Action::Decrement);
    node
}

impl StripElement {
    pub(super) fn transport_nodes(&self, placed: &mut Placed, builder: &mut A11ySubtreeBuilder) {
        let play_id = builder.synthetic_node_id("play");
        placed.nodes.play = placed.viewport.push(
            builder,
            play_id,
            span_bounds(placed.layout.play, placed.content),
            play_node(self.view.playing, &self.labels),
            None,
        );
        let seek_id = builder.synthetic_node_id("seek");
        placed.nodes.seek = placed.viewport.push(
            builder,
            seek_id,
            span_bounds(placed.layout.seek, placed.content),
            seek_node(self.view.position, self.view.duration, &self.labels),
            None,
        );
        let mute_id = builder.synthetic_node_id("mute");
        placed.nodes.mute = placed.viewport.push(
            builder,
            mute_id,
            span_bounds(placed.layout.mute, placed.content),
            mute_node(self.view.muted, &self.labels),
            None,
        );
        let cache = self.cache.borrow();
        if !self.view.framed
            && let (Some(volume), Some(span)) = (&cache.volume, placed.layout.volume)
        {
            let id = builder.synthetic_node_id("volume");
            placed.nodes.volume = placed.viewport.push(
                builder,
                id,
                span_bounds(span, placed.content),
                slider(self.view.level, self.labels.volume.as_ref()),
                None,
            );
            set_active_descendant(builder.parent_node(), placed.nodes.volume, volume.focused);
        }
    }

    /// Every control's assistive action, each counted as activity first so a host that hides its idle strip keeps it up.
    fn media_actions(&self, nodes: &Nodes) -> Vec<(NodeId, Action, MediaAction)> {
        let mut actions: Vec<(NodeId, Action, MediaAction)> = Vec::new();
        let mut add = |id, action, run: MediaAction| {
            let on_input = self.on_input.clone();
            let touched: MediaAction = Box::new(move |window, cx| {
                on_input(StripInput::Touched, window, cx);
                run(window, cx);
            });
            actions.push((id, action, touched));
        };
        let send = |inputs: Vec<StripInput>| -> MediaAction {
            let on_input = self.on_input.clone();
            Box::new(move |window, cx| {
                for input in &inputs {
                    on_input(*input, window, cx);
                }
            })
        };
        if let Some(id) = nodes.play {
            add(id, Action::Click, send(vec![StripInput::Toggle]));
        }
        let (position, duration) = (self.view.position, self.view.duration);
        if let Some(id) = nodes.seek.filter(|_| duration > 0) {
            for (action, delta) in [
                (Action::Increment, SEEK_STEP_MS),
                (Action::Decrement, -SEEK_STEP_MS),
            ] {
                let target = (position + delta).clamp(0, duration);
                let fraction = (target as f32 / duration as f32).clamp(0., 1.);
                let inputs = vec![StripInput::ScrubPress(fraction), StripInput::ScrubRelease];
                add(id, action, send(inputs));
            }
        }
        if let Some(id) = nodes.mute {
            add(id, Action::Click, send(vec![StripInput::Mute]));
        }
        if let (Some(volume), Some(id)) = (&self.cache.borrow().volume, nodes.volume) {
            for (action, step) in [
                (Action::Increment, VOLUME_STEP),
                (Action::Decrement, -VOLUME_STEP),
            ] {
                let adjust = volume.adjust.clone();
                add(id, action, Box::new(move |_, cx| adjust(step, cx)));
            }
        }
        actions
    }

    pub(super) fn register_media_actions(&self, placed: &Placed, window: &mut Window) {
        for (id, action, run) in self.media_actions(&placed.nodes) {
            window.on_a11y_action(id, action, move |_, window, cx| run(window, cx));
        }
    }

    pub(super) fn paint_volume(&self, span: Bounds<Pixels>, caption: f32, window: &mut Window) {
        let cache = self.cache.borrow();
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

#[cfg(test)]
#[path = "volume_touch_tests.rs"]
mod touch_tests;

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
fn transport_controls_expose_localized_labels_and_actions() {
    let labels = StripLabels {
        play: "Abspielen".into(),
        pause: "Pause".into(),
        seek: "Position".into(),
        mute: "Stummschalten".into(),
        unmute: "Stummschaltung aufheben".into(),
        volume: "Lautstärke".into(),
    };
    let play = play_node(false, &labels);
    assert_eq!(play.role(), Role::Button);
    assert_eq!(play.label(), Some("Abspielen"));
    assert!(play.supports_action(Action::Click));

    let pause = play_node(true, &labels);
    assert_eq!(pause.label(), Some("Pause"));

    let seek = seek_node(10_000, 60_000, &labels);
    assert_eq!(seek.role(), Role::Slider);
    assert_eq!(seek.label(), Some("Position"));
    assert_eq!(seek.numeric_value(), Some(10_000.));
    assert_eq!(seek.max_numeric_value(), Some(60_000.));
    assert!(seek.supports_action(Action::Increment));
    assert!(seek.supports_action(Action::Decrement));

    let mute = mute_node(true, &labels);
    assert_eq!(mute.role(), Role::Button);
    assert_eq!(mute.label(), Some("Stummschaltung aufheben"));
    assert_eq!(mute.toggled(), None);
    assert!(mute.supports_action(Action::Click));

    let unmuted = mute_node(false, &labels);
    assert_eq!(unmuted.label(), Some("Stummschalten"));
    assert_eq!(unmuted.toggled(), None);

    let volume = slider(35, labels.volume.as_ref());
    assert_eq!(volume.role(), Role::Slider);
    assert_eq!(volume.label(), Some("Lautstärke"));
    assert_eq!(volume.numeric_value(), Some(35.));
    assert_eq!(volume.min_numeric_value(), Some(0.));
    assert_eq!(volume.max_numeric_value(), Some(100.));
    assert_eq!(volume.numeric_value_step(), Some(5.));
    assert!(volume.supports_action(Action::Increment));
    assert!(volume.supports_action(Action::Decrement));
}

#[gpui::test]
fn mirrored_strip_play_a11y_bounds_match_painted_rectangle(cx: &mut gpui::TestAppContext) {
    use super::{StripCache, StripView};
    use crate::g2::media_preview::ink::{size as board, MediaInk};
    use crate::list::bench::bench_typeface;
    use gpui::{canvas, div, point, prelude::*, px, size, Element, Render};
    use std::cell::{Cell, RefCell};

    struct MirroredStrip {
        checked: Rc<Cell<bool>>,
    }

    impl Render for MirroredStrip {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let checked = self.checked.clone();
            div().size_full().child(
                canvas(
                    move |_, window, cx| {
                        if !window.is_a11y_active() || window.viewport_size().width != px(1000.) {
                            return;
                        }
                        let bounds =
                            Bounds::new(point(px(50.), px(10.)), size(px(902.), px(board::STRIP)));
                        let cache = Rc::new(RefCell::new(StripCache::default()));
                        let mut element = StripElement {
                            view: StripView {
                                playing: false,
                                muted: false,
                                framed: false,
                                position: 0,
                                duration: 2_000,
                                scrub: None,
                                level: 100,
                            },
                            ink: MediaInk::inherited(
                                &window.text_style(),
                                crate::palette::Theme::default(),
                            ),
                            typeface: bench_typeface(),
                            cache: cache.clone(),
                            labels: StripLabels::default(),
                            on_input: Rc::new(|_, _, _| {}),
                        };
                        let placed = element.prepaint(None, None, bounds, &mut (), window, cx);
                        let a11y_play = placed
                            .viewport
                            .clipped_device_bounds(span_bounds(placed.layout.play, placed.content))
                            .expect("play a11y bounds");
                        let painted_play = span_bounds(placed.layout.play, placed.content);
                        let vw = f32::from(window.viewport_size().width);
                        let scale = f64::from(window.scale_factor());
                        let expected_left = f64::from(vw - f32::from(painted_play.right())) * scale;
                        let expected_right = f64::from(vw - f32::from(painted_play.left())) * scale;
                        assert_eq!(a11y_play.x0, expected_left);
                        assert_eq!(a11y_play.x1, expected_right);
                        assert!(
                            a11y_play.x0 > 500. * scale,
                            "Play in a mirrored strip paints and reports on the physical right"
                        );
                        checked.set(true);
                    },
                    |_, (), _, _| {},
                )
                .size_full(),
            )
        }
    }

    let checked = Rc::new(Cell::new(false));
    let (_, cx) = cx.add_window_view(|window, _| {
        window.set_layout_mirrored(true);
        MirroredStrip {
            checked: checked.clone(),
        }
    });
    cx.simulate_resize(size(px(1000.), px(120.)));
    cx.simulate_accessibility_activation();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    assert!(checked.get(), "mirrored strip check must run");
}
