//! Which queued requests a choice of Recent ends, and which queued histories a newer place ends.
use super::*;
use crate::{backend::Backend, state::tests::shell_with, window::rail};
use flea::ui_logic_rail_places::order::{recent_entry, Heading};

fn producer(cx: &mut gpui::TestAppContext) -> gpui::Entity<Producer> {
    let sections = vec![RailSection {
        heading: Heading::None,
        rows: vec![recent_entry()],
    }];
    let catalog = Arc::new(crate::test_catalogs::english());
    cx.new(|cx| Producer::from_sections(catalog, sections, "/bin/false".into(), cx))
}

fn row(kind: Kind) -> RailEntry {
    RailEntry {
        kind,
        ..RailEntry::default()
    }
}

/// What the window would still act on, by the check it makes as it delivers each request.
fn delivered(producer: &Producer) -> Vec<(usize, Event)> {
    let requests = producer.drain_events().into_iter();
    requests
        .filter(|request| !producer.superseded(request))
        .map(|request| (request.side, request.event))
        .collect()
}

#[gpui::test]
fn recent_chosen_ends_only_the_opens_queued_on_its_own_side(cx: &mut gpui::TestAppContext) {
    let producer = producer(cx);
    producer.update(cx, |producer, cx| {
        let locked = RailEntry {
            cannot_unlock: true,
            ..row(Kind::Volume)
        };
        let kept = [
            Event::Activate(locked),
            Event::Menu(row(Kind::PluginRow)),
            Event::Rename {
                entry: row(Kind::Share),
                label: "New".into(),
            },
        ];
        producer.side = 1;
        producer.queue(Event::Activate(row(Kind::PluginRow)));
        producer.side = 0;
        for kind in [Kind::PluginRow, Kind::Share, Kind::Volume, Kind::Tag] {
            producer.queue(Event::Activate(row(kind)));
        }
        producer.queue(Event::Open("/older".into()));
        producer.queue(Event::Trash);
        for event in &kept {
            producer.queue(event.clone());
        }
        producer.activate(0, cx);
        let mut expected = vec![(1, Event::Activate(row(Kind::PluginRow)))];
        expected.extend(kept.map(|event| (0, event)));
        assert_eq!(delivered(producer), expected);
        assert!(producer.recent_pending.is_some(), "the history is asked");
    });
}

#[gpui::test]
fn recent_cancelled_ends_a_queued_history_on_its_own_side_only(cx: &mut gpui::TestAppContext) {
    let producer = producer(cx);
    producer.update(cx, |producer, cx| {
        let menu = Event::Menu(row(Kind::PluginRow));
        producer.queue(Event::Recent(Vec::new()));
        producer.queue(menu.clone());
        producer.side = 1;
        producer.queue(Event::Recent(Vec::new()));
        producer.activate(0, cx);
        // Choosing Recent again asks for a new history without withdrawing one that already came.
        producer.cancel_recent(0);
        assert!(producer.recent_pending.is_some(), "side 1 still waits");
        producer.cancel_recent(1);
        assert!(producer.recent_pending.is_none());
        assert_eq!(delivered(producer), [(0, menu)]);
    });
}

/// Every request of a burst leaves in one move of the whole queue, in order, and the queue keeps no room for it.
#[gpui::test]
fn recent_routing_takes_a_whole_burst_in_order_and_keeps_no_room(cx: &mut gpui::TestAppContext) {
    let (backend, _requests) = Backend::test_lines();
    let (shell, mut cx) = cx.add_window_view(|_, cx| {
        let mut shell = shell_with(backend, cx);
        shell.mount_rail(cx);
        shell
    });
    cx.run_until_parked();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let sink = heard.clone();
    cx.update(|_, cx| {
        cx.subscribe(&shell, move |_, request: &rail::Request, _| {
            sink.borrow_mut().push(request.id)
        })
        .detach()
    });
    let places = shell.read_with(&cx, |shell, _| shell.rail.as_ref().unwrap().places.clone());
    // No Trash is mounted here, so each request reaches the window's observers.
    let asked: Vec<u64> = places.update(&mut cx, |producer, _| {
        (0..128).for_each(|_| producer.queue(Event::Trash));
        let events = producer.events.borrow();
        events.iter().map(|request| request.id).collect()
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    cx.run_until_parked();
    assert_eq!(*heard.borrow(), asked);
    places.read_with(&cx, |producer, _| {
        assert_eq!(producer.events.borrow().capacity(), 0)
    });
}

/// Another tab ends what was asked in the tab left, on its own side only; a walk of the rail ends no open, only its keyboard.
#[gpui::test]
fn recent_ranks_end_a_side_with_its_tab_and_only_the_keyboard_with_a_walk(
    cx: &mut gpui::TestAppContext,
) {
    let producer = producer(cx);
    producer.update(cx, |producer, cx| {
        let ask = |producer: &mut Producer, side, cx: &mut Context<Producer>| {
            producer.side = side;
            producer.choose(false, cx);
            producer.request(Event::Activate(row(Kind::PluginRow)))
        };
        let (left, right) = (ask(producer, 0, cx), ask(producer, 1, cx));
        let history = producer.request(Event::Recent(Vec::new()));
        producer.side = 0;
        let asked = producer.request(Event::Recent(Vec::new()));
        producer.ranks.leave_tab(0);
        assert!(producer.superseded(&left) && producer.superseded(&asked));
        assert!(!producer.superseded(&history));
        // The tab shown now reads its own history again while the tab left still waits for one.
        producer.recent_pending = Some(asked);
        producer.read_recent("/nonexistent/recent".into(), cx);
        let reread = producer.recent_pending.take().unwrap();
        assert!(!producer.superseded(&reread));
        assert!(!producer.hands_keyboard(0, left.choice));
        assert!(!producer.superseded(&right), "the other pane keeps its own");
        assert!(producer.hands_keyboard(1, right.choice));
        let next = ask(producer, 0, cx);
        assert!(!producer.superseded(&next), "the tab shown takes new rows");
        assert!(producer.hands_keyboard(0, next.choice));
        producer.ranks.keep_keyboard();
        for request in [next, right] {
            assert!(!producer.superseded(&request), "the row still opens");
            assert!(!producer.hands_keyboard(request.side, request.choice));
        }
    });
}

/// A newer choice outranks an older one only on its own side, and only once it took that side.
#[gpui::test]
fn recent_ranks_judge_each_side_by_its_own_choices(cx: &mut gpui::TestAppContext) {
    let producer = producer(cx);
    producer.update(cx, |producer, cx| {
        let mut ask = |producer: &mut Producer, side| {
            producer.side = side;
            producer.choose(false, cx);
            producer.request(Event::Open("/fixture".into()))
        };
        let (older, other) = (ask(producer, 0), ask(producer, 1));
        assert!(producer.hands_keyboard(0, older.choice));
        let newer = ask(producer, 0);
        assert!(!producer.superseded(&older), "the newer row moved nothing");
        assert!(!producer.hands_keyboard(0, older.choice));
        producer.taken(0, newer.choice);
        assert!(producer.superseded(&older));
        assert!(!producer.superseded(&newer) && !producer.superseded(&other));
        assert!(
            producer.hands_keyboard(0, newer.choice) && producer.hands_keyboard(1, other.choice)
        );
        producer.model.borrow_mut().pointer_focus = true;
        assert!(
            !producer.hands_keyboard(0, newer.choice),
            "the pointer acted since"
        );
    });
}
