//! An assistive media action counts as strip activity, so Quick Look's idle controls stay up while it is used.
use super::{super::StripCache, *};
use crate::g2::media_preview::{ink::MediaInk, strip::StripView};
use gpui::{Empty, TestAppContext, TextStyle};
use std::cell::RefCell;

fn strip(sent: &Rc<RefCell<Vec<StripInput>>>, steps: &Rc<RefCell<Vec<i32>>>) -> StripElement {
    let inputs = sent.clone();
    let steps = steps.clone();
    StripElement {
        view: StripView {
            playing: true,
            muted: false,
            framed: false,
            position: 10_000,
            duration: 20_000,
            scrub: None,
            level: 50,
        },
        ink: MediaInk::inherited(&TextStyle::default(), crate::palette::Theme::default()),
        typeface: crate::list::bench::bench_typeface(),
        cache: Rc::new(RefCell::new(StripCache {
            volume: Some(VolumeControl {
                generation: 1,
                focused: false,
                adjust: Rc::new(move |step, _| steps.borrow_mut().push(step)),
            }),
            ..StripCache::default()
        })),
        labels: StripLabels::default(),
        on_input: Rc::new(move |input, _, _| inputs.borrow_mut().push(input)),
    }
}

#[gpui::test]
fn every_media_accessibility_action_touches_the_strip_before_it_acts(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let steps = Rc::new(RefCell::new(Vec::new()));
    let strip = strip(&sent, &steps);
    let id = |at| Some(NodeId(at));
    let actions = strip.media_actions(&Nodes {
        play: id(1),
        seek: id(2),
        mute: id(3),
        volume: id(4),
    });
    let expected: [(u64, Action, &[StripInput], Option<i32>); 6] = [
        (1, Action::Click, &[StripInput::Toggle], None),
        (
            2,
            Action::Increment,
            &[StripInput::ScrubPress(0.75), StripInput::ScrubRelease],
            None,
        ),
        (
            2,
            Action::Decrement,
            &[StripInput::ScrubPress(0.25), StripInput::ScrubRelease],
            None,
        ),
        (3, Action::Click, &[StripInput::Mute], None),
        (4, Action::Increment, &[], Some(VOLUME_STEP)),
        (4, Action::Decrement, &[], Some(-VOLUME_STEP)),
    ];
    assert_eq!(actions.len(), expected.len());
    for ((node, action, run), (at, wanted, inputs, step)) in actions.iter().zip(expected) {
        assert_eq!((*node, *action), (NodeId(at), wanted));
        cx.update(|window, cx| run(window, cx));
        let mut touched = vec![StripInput::Touched];
        touched.extend_from_slice(inputs);
        assert_eq!(sent.take(), touched, "node {at} {wanted:?}");
        assert_eq!(steps.take(), Vec::from_iter(step), "node {at} {wanted:?}");
    }
}
