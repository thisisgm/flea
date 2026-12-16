use super::{state::Plan, test_support::World, MAX};
use gpui::proptest::{self, prelude::*, test_runner::RngSeed};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
enum Action {
    Open,
    Close(usize),
    Activate(usize),
    Duplicate(usize),
    Reorder(usize, usize),
    MoveCurrent(isize),
    CloseOthers(usize),
}

fn actions() -> impl Strategy<Value = Action> {
    let slot = || 0..=MAX;
    prop_oneof![
        Just(Action::Open),
        slot().prop_map(Action::Close),
        slot().prop_map(Action::Activate),
        slot().prop_map(Action::Duplicate),
        (slot(), slot()).prop_map(|(from, to)| Action::Reorder(from, to)),
        (-12..=12isize).prop_map(Action::MoveCurrent),
        slot().prop_map(Action::CloseOthers),
    ]
}

proptest::proptest! {
    #![proptest_config(ProptestConfig {
        cases: 112,
        failure_persistence: None,
        rng_seed: RngSeed::Fixed(0),
        ..ProptestConfig::default()
    })]

    #[test]
    fn strip_preserves_order_and_active_identity(
        initial in 1..=MAX,
        actions in proptest::collection::vec(actions(), 1..50),
    ) {
        let mut world = World::new(initial);
        if initial == 1 {
            world.tabs.restore(&world.pane, &Plan { paths: vec!["/files".into()], index: 0 });
        }
        let mut expected = world.identities();
        let mut seen: BTreeSet<_> = expected.iter().copied().collect();
        let mut active = expected[world.tabs.current()];
        for (step, action) in actions.into_iter().enumerate() {
            let count = expected.len();
            let current = expected.iter().position(|id| *id == active)
                .ok_or_else(|| TestCaseError::fail("model lost the active tab"))?;
            let mut new = None;
            match action {
                Action::Open => {
                    world.tabs.open_new(&mut world.pane, Some(format!("/files/open-{step}")));
                    if count < MAX {
                        new = Some(count);
                    }
                }
                Action::Close(slot) => {
                    world.tabs.close_at(&mut world.pane, slot);
                    if count > 1 && slot < count {
                        let removed = expected.remove(slot);
                        if removed == active {
                            active = expected[slot.min(expected.len() - 1)];
                        }
                    }
                }
                Action::Activate(slot) => {
                    world.tabs.select_at(&mut world.pane, slot);
                    if let Some(id) = expected.get(slot) {
                        active = *id;
                    }
                }
                Action::Duplicate(slot) => {
                    world.tabs.duplicate(&mut world.pane, slot);
                    if count < MAX && slot < count {
                        new = Some(slot + 1);
                    }
                }
                Action::Reorder(from, to) => {
                    world.tabs.move_tab(&mut world.pane, from, to);
                    if from < count && to < count {
                        rotate(&mut expected, from, to);
                    }
                }
                Action::MoveCurrent(delta) => {
                    world.tabs.move_current(&mut world.pane, delta);
                    let to = current.saturating_add_signed(delta).min(count - 1);
                    rotate(&mut expected, current, to);
                }
                Action::CloseOthers(slot) => {
                    world.tabs.close_others(&mut world.pane, slot);
                    if let Some(id) = expected.get(slot) {
                        active = *id;
                        expected = vec![active];
                    }
                }
            }
            world.pane.busy = false;
            let actual = world.identities();
            if let Some(slot) = new {
                let id = *actual.get(slot)
                    .ok_or_else(|| TestCaseError::fail("new tab missing at its insertion slot"))?;
                prop_assert!(seen.insert(id), "reused tab identity {}", id);
                expected.insert(slot, id);
                active = id;
            }
            prop_assert_eq!(&actual, &expected, "after {:?}", action);
            prop_assert_eq!(world.tabs.count(), expected.len());
            prop_assert_eq!(actual.get(world.tabs.current()), Some(&active), "after {:?}", action);
            for (slot, id) in expected.iter().enumerate() {
                prop_assert_eq!(world.tabs.resolve(*id), Some(slot));
            }
        }
    }
}

fn rotate(identities: &mut [u64], from: usize, to: usize) {
    if from < to {
        identities[from..=to].rotate_left(1);
    } else {
        identities[to..=from].rotate_right(1);
    }
}
