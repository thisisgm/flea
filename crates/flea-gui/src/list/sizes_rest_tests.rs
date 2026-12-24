use super::*;
use crate::{
    backend::Backend,
    list::sizes::{Reply as SizeReply, SETTLE_MS},
    navigation::sort::Size,
    state::tests::shell_with,
    window::startup::View,
};
use flea::protocol::Reply;
use gpui::{px, size, Entity, TestAppContext, VisualTestContext};

const WALK: Duration = Duration::from_millis(400);
const ANSWER: Size = Size {
    bytes: 120,
    partial: false,
};

fn install(shell: &mut Shell, listing: usize, mtime: i64) {
    let host = shell.panes[0].as_mut().unwrap();
    let path = host.pane.path().to_owned();
    let wide = RowFacts {
        name: "wide".into(),
        dir: true,
        mtime,
        ..Default::default()
    };
    host.pane.receive(Reply::Listed { path, total: 1 }).unwrap();
    host.pane
        .receive(Reply::Rows {
            start: 0,
            listing,
            rows: vec![wide],
        })
        .unwrap();
    host.changed(&shell.locale);
}

struct Rig<'a> {
    shell: Entity<Shell>,
    cx: &'a mut VisualTestContext,
    lines: Box<dyn FnMut() -> Option<String>>,
}

impl<'a> Rig<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        let (backend, lines) = Backend::test_lines();
        let (shell, cx) = cx.add_window_view(|_, cx| {
            let mut shell = shell_with(backend, cx);
            shell.view = View::List;
            install(&mut shell, 3, 1);
            let host = shell.panes[0].as_mut().unwrap();
            host.sizes = State::settled_fixture(host.pane.held.clone(), host.path.clone(), "");
            shell
        });
        cx.simulate_resize(size(px(1050.), px(550.)));
        cx.run_until_parked();
        let lines = Box::new(lines);
        let mut rig = Self { shell, cx, lines };
        rig.wait(Duration::from_millis(SETTLE_MS));
        assert_eq!(rig.asks(), 1, "the folder's first walk waits for nothing");
        rig
    }

    fn wait(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
    }

    fn asks(&mut self) -> usize {
        std::iter::from_fn(&mut self.lines)
            .filter(|line| line.contains(r#""c":"dirsize""#))
            .count()
    }

    fn answer(&mut self, listing: usize) {
        self.shell.update(self.cx, |shell, cx| {
            let reply = SizeReply::Sized {
                listing: Some(listing),
                row: 0,
                size: ANSWER,
                took: WALK,
            };
            assert!(shell.list_details(0, reply, cx).is_some());
        });
    }

    fn relist(&mut self, listing: usize, mtime: i64, watched: bool) {
        self.shell.update(self.cx, |shell, cx| {
            if watched {
                shell.panes[0].as_mut().unwrap().sizes.rests.watched();
            }
            install(shell, listing, mtime);
            cx.notify();
        });
        self.cx.run_until_parked();
        self.wait(Duration::from_millis(SETTLE_MS));
    }

    fn drawn(&self) -> Option<Size> {
        self.shell.read_with(self.cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().sizes.sizes.size_for(0)
        })
    }
}

#[gpui::test]
fn a_busy_parent_walks_an_unkept_folder_once_per_rest_and_keeps_its_figure(
    cx: &mut TestAppContext,
) {
    let mut rig = Rig::new(cx);
    rig.answer(3);
    for listing in 4..12 {
        rig.relist(listing, 1, true);
        assert_eq!(rig.asks(), 0, "a watched re-list must not walk it again");
        assert_eq!(rig.drawn(), Some(ANSWER));
    }
    // No further re-list comes, and the figure still catches up by itself.
    rig.wait(WALK * FACTOR);
    assert_eq!(rig.asks(), 1);
}

#[gpui::test]
fn this_windows_own_reread_walks_at_once(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.answer(3);
    rig.relist(4, 1, false);
    assert_eq!(rig.asks(), 1);
}

#[gpui::test]
fn a_folder_whose_own_entry_changed_walks_at_once(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.answer(3);
    rig.relist(4, 2, true);
    assert_eq!(rig.asks(), 1);
}

#[gpui::test]
fn a_resting_folder_that_lost_its_figure_walks_at_once(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.answer(3);
    rig.relist(4, 1, true);
    assert_eq!(rig.asks(), 0);
    rig.shell.update(rig.cx, |shell, cx| {
        let sizes = &mut shell.panes[0].as_mut().unwrap().sizes;
        // What scrolling the row off the screen does to a carried figure.
        sizes.sizes.retain_previous(&[]);
        sizes.key = None;
        cx.notify();
    });
    rig.cx.run_until_parked();
    rig.wait(Duration::from_millis(SETTLE_MS));
    assert_eq!(rig.asks(), 1);
}

#[test]
fn a_walk_cut_twice_without_an_answer_rests() {
    let held = Held {
        rows: vec![RowFacts {
            name: "wide".into(),
            dir: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let start = Instant::now();
    let mut rests = Rests {
        asked: Some(start),
        ..Default::default()
    };
    let first = start + WALK;
    rests.cut(&held, &[0], first);
    assert_eq!(rests.until("wide", true, first), None, "one cut asks again");
    rests.asked = Some(first);
    let second = first + WALK;
    rests.cut(&held, &[0], second);
    assert_eq!(
        rests.until("wide", true, second),
        Some(second + WALK * FACTOR)
    );
    rests.answered(&held, 0, Duration::from_secs(9), second);
    assert_eq!(rests.until("wide", true, second), Some(second + LONGEST));
}

#[test]
fn visiting_more_folders_than_the_size_cache_holds_keeps_the_rests_bounded() {
    let names = |from: usize| Held {
        rows: (from..from + 2 * CAP)
            .map(|row| RowFacts {
                name: format!("folder-{row}"),
                dir: true,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let start = Instant::now();
    let mut rests = Rests {
        asked: Some(start),
        ..Default::default()
    };
    let held = names(0);
    for row in 0..2 * CAP {
        let now = start + Duration::from_millis(row as u64);
        rests.answered(&held, row, WALK, now);
        assert!(rests.names.len() <= CAP);
    }
    let end = start + Duration::from_millis(2 * CAP as u64);
    assert_eq!(rests.until("folder-0", true, end), None);
    let newest = format!("folder-{}", 2 * CAP - 1);
    assert!(rests.until(&newest, true, end).is_some());
    // Stopped walks count too, and ended rests make room before a running one does.
    let later = end + LONGEST;
    let rows: Vec<_> = (0..2 * CAP).collect();
    rests.cut(&names(2 * CAP), &rows, later);
    assert!(rests.names.len() <= CAP);
    assert!(!rests.names.contains_key(&newest));
}

#[test]
fn a_walk_reports_its_own_time() {
    let took = |line| took(&flea::jsondoc::parse(line).unwrap());
    assert_eq!(took(r#"{"ms":12.500}"#), Duration::from_micros(12_500));
    assert_eq!(took(r#"{"ms":-1}"#), Duration::ZERO);
    assert_eq!(took("{}"), Duration::ZERO);
}
