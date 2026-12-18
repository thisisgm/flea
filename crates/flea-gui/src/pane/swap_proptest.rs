use super::{Generation, Session};
use crate::pane::Pane;
use flea::{
    protocol::Reply,
    ui_logic_file_search::{Mode, Session as SearchSession},
};
use gpui::proptest::{self, prelude::*, test_runner::RngSeed};

#[derive(Clone, Copy, Debug)]
enum Action {
    Open,
    Query,
    Cancel,
    Close,
    Listed(u8),
    Rows(u8),
}

fn actions() -> impl Strategy<Value = Action> {
    prop_oneof![
        Just(Action::Open),
        Just(Action::Query),
        Just(Action::Cancel),
        Just(Action::Close),
        (0..3u8).prop_map(Action::Listed),
        (0..3u8).prop_map(Action::Rows),
    ]
}

#[derive(Default)]
struct Model {
    core: SearchSession,
    pending: bool,
    shown: usize,
}

impl Model {
    fn reply_generation(&self, offset: u8) -> u64 {
        match offset {
            0 => self.core.r#gen.max(1),
            1 => self.core.r#gen.saturating_sub(1).max(1),
            _ => self.core.r#gen + 1,
        }
    }

    fn drops(&self, generation: u64) -> bool {
        generation != 0
            && (self.core.leaving
                || self.core.mode == Mode::Off
                || generation != self.core.r#gen
                || generation <= self.core.opened_gen)
    }
}

proptest::proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        failure_persistence: None,
        rng_seed: RngSeed::Fixed(0),
        ..ProptestConfig::default()
    })]

    #[test]
    fn pane_swap_matches_the_legacy_gate_and_listed_rows_pair(
        actions in proptest::collection::vec(actions(), 1..96),
    ) {
        let mut model = Model::default();
        let mut pane = Pane::new("/d".into(), 620.);
        prop_assert!(!pane.receive_at(Reply::Listed { path: "/d".into(), total: 0 }, 0).unwrap(), "listed alone must not draw");
        prop_assert!(pane.receive_at(Reply::Rows { start: 0, rows: vec![], listing: 1 }, 1).unwrap(), "initial rows must draw");
        model.shown = 1;
        for (step, action) in actions.into_iter().enumerate() {
            match action {
                Action::Open => {
                    model.core.mode = Mode::Typing;
                    model.core.leaving = false;
                    model.core.opened_gen = model.core.r#gen;
                }
                Action::Query if model.core.mode != Mode::Off && !model.core.leaving => {
                    model.core.r#gen += 1;
                    model.core.query = format!("query{step}");
                }
                Action::Cancel if model.core.mode != Mode::Off => model.core.leaving = true,
                Action::Close => {
                    model.core.mode = Mode::Off;
                    model.core.leaving = false;
                }
                Action::Listed(offset) => {
                    let raw = model.reply_generation(offset);
                    if !model.drops(raw) {
                        model.pending = true;
                    }
                    prop_assert!(!pane.receive_session(
                        Reply::Listed { path: "/d".into(), total: 1 },
                        Generation::from_wire(raw),
                        step as u64,
                    ).unwrap(), "search listed alone must not draw");
                }
                Action::Rows(offset) => {
                    let raw = model.reply_generation(offset);
                    let listing = step + 2;
                    let lands = !model.drops(raw) && model.pending;
                    if lands {
                        model.pending = false;
                        model.shown = listing;
                    }
                    prop_assert_eq!(pane.receive_session(
                        Reply::Rows { start: 0, rows: vec![Default::default()], listing },
                        Generation::from_wire(raw),
                        step as u64,
                    ).unwrap(), lands);
                }
                _ => {}
            }
            let prior = pane.swap.session.generation();
            pane.swap.publish_search(Session::from_search(&model.core), 40);
            let session = &pane.swap.session;
            prop_assert_eq!(session.generation().raw(), model.core.r#gen);
            prop_assert_eq!(session.opened_generation().raw(), model.core.opened_gen);
            prop_assert!(session.opened_generation() <= session.generation());
            prop_assert!(session.generation() == prior || Some(session.generation()) == prior.next());
            for raw in 0..=model.core.r#gen + 1 {
                prop_assert_eq!(session.drops(Generation::from_wire(raw)), model.drops(raw));
            }
            prop_assert_eq!(pane.swap.pending.is_some(), model.pending);
            prop_assert_eq!(pane.held.listing, model.shown);
        }
    }
}
