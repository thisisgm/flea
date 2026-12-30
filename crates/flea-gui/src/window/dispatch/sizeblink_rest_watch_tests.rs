//! A foreign change rests a costly folder walk; everything this window asks for itself walks at once.
use super::super::{asked_on, lists, open_in, receive, DONE, WATCH};
use crate::{
    backend::{Backend, Event as BackendEvent},
    list::sizes::Reply as SizeReply,
    state::Shell,
    window::{dispatch::test_shell::sent, navigate::Step, startup::View},
};
use flea::protocol::{Reply, RowFacts};
use gpui::{Context, Entity, TestAppContext, VisualTestContext, Window};
use std::time::Duration;

#[path = "sizeblink_rest_watch_own_tests.rs"]
mod own;

const WALK_MS: u64 = 400;
// Fifty times the walk above.
const REST: Duration = Duration::from_secs(20);
const SETTLE: Duration = Duration::from_millis(120);
const FOLDERS: usize = 60;

fn folders(count: usize, mtime: i64) -> Vec<RowFacts> {
    (0..count)
        .map(|index| RowFacts {
            name: format!("d{index:04}"),
            source: Some(format!("1:{index}:16877")),
            dir: true,
            mtime,
            ..Default::default()
        })
        .collect()
}

struct Rig {
    shell: Entity<Shell>,
    cx: VisualTestContext,
    side: usize,
    path: String,
    count: usize,
}

impl Rig {
    // The first listing landed, its class known and its first walk asked but not answered.
    fn walking(cx: &mut TestAppContext, view: &str, side: usize, count: usize) -> Self {
        let (shell, mut cx) = open_in(cx, "default", view);
        let path = asked_on(&shell, &mut cx, side);
        let mut rig = Self {
            shell,
            cx,
            side,
            path,
            count,
        };
        rig.land(1);
        let class = SizeReply::Filesystem {
            path: rig.path.clone(),
            class: "local".into(),
        };
        rig.receive(BackendEvent::ListDetails(class));
        rig.wait(SETTLE);
        assert_eq!(rig.asks(), 1, "the first walk waits for nothing");
        rig
    }

    // Every drawn folder answered, so each holds a figure and a rest of its own.
    fn rested(cx: &mut TestAppContext, view: &str, side: usize, count: usize) -> Self {
        let mut rig = Self::walking(cx, view, side, count);
        rig.answer();
        rig
    }

    fn update<R>(
        &mut self,
        run: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        let out = self
            .cx
            .update(|window, cx| shell.update(cx, |shell, cx| run(shell, window, cx)));
        self.cx.run_until_parked();
        out
    }

    fn receive(&mut self, event: BackendEvent) {
        receive(&self.shell, &mut self.cx, self.side, event);
    }

    fn wait(&mut self, time: Duration) {
        self.cx.run_until_parked_with_frame();
        self.cx.advance_clock(time);
        self.cx.run_until_parked_with_frame();
    }

    // The dirsize requests since the last call.
    fn asks(&mut self) -> usize {
        self.cx.run_until_parked();
        sent()
            .iter()
            .filter(|line| line.contains(r#""c":"dirsize""#))
            .count()
    }

    fn answer(&mut self) {
        let (listing, drawn) = self.shell.read_with(&self.cx, |shell, _| {
            let host = shell.panes[self.side].as_ref().unwrap();
            (host.pane.held.listing, host.pane.visible_rows())
        });
        for row in 0..drawn.min(self.count) {
            self.receive(Backend::test_reply_line(&format!(
                r#"{{"t":"dirsized","listing":{listing},"row":{row},"bytes":120,"partial":false,"ms":{WALK_MS}.0}}"#
            )));
        }
        assert!(self.drawn(), "the answers are drawn");
    }

    fn drawn(&self) -> bool {
        self.shell.read_with(&self.cx, |shell, _| {
            let sizes = &shell.panes[self.side].as_ref().unwrap().sizes;
            sizes.dir_sizes().size_for(0).is_some()
        })
    }

    fn busy(&self) -> bool {
        self.shell.read_with(&self.cx, |shell, _| {
            shell.panes[self.side].as_ref().unwrap().pane.busy()
        })
    }

    // Another program's change, up to its re-list going out.
    fn change(&mut self) {
        let before = lists(&self.shell, &mut self.cx, self.side);
        self.receive(BackendEvent::Changed {
            path: self.path.clone(),
        });
        self.wait(WATCH);
        assert!(self.busy(), "the watched re-list is out");
        assert_eq!(lists(&self.shell, &mut self.cx, self.side), before + 1);
    }

    fn land(&mut self, mtime: i64) {
        self.answer_list(mtime);
        assert!(!self.busy(), "the listing landed");
    }

    fn answer_list(&mut self, mtime: i64) {
        let (side, path, rows) = (self.side, self.path.clone(), folders(self.count, mtime));
        assert!(self.busy(), "a listing is out");
        self.update(|shell, window, cx| landing(shell, side, &path, rows, window, cx));
        self.cx.run_until_parked_with_frame();
    }

    // The read this window owes can go out as the watched one lands.
    fn land_all(&mut self) {
        for _ in 0..3 {
            if self.busy() {
                self.answer_list(1);
            }
        }
        assert!(!self.busy(), "both reads landed");
    }

    fn step(&mut self, step: Step) {
        let side = self.side;
        self.update(|shell, window, cx| {
            let _ = shell.step(side, step, window, cx);
        });
    }

    fn view(&mut self, view: View) {
        self.update(|shell, _, cx| {
            shell.view = view;
            cx.notify();
        });
        self.wait(SETTLE);
    }

    fn rests(&mut self, why: &str) {
        self.wait(SETTLE);
        assert_eq!(self.asks(), 0, "{why}");
    }

    fn walks(&mut self, why: &str) {
        self.wait(SETTLE);
        assert_eq!(self.asks(), 1, "{why}");
    }

    fn done(mut self) {
        self.shell
            .update(&mut self.cx, |shell, _| shell.stop_for_app_quit());
    }
}

// The backend's whole answer to the listing out, inside the caller's own update.
fn landing(
    shell: &mut Shell,
    side: usize,
    path: &str,
    mut rows: Vec<RowFacts>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let pane = &shell.panes[side].as_ref().unwrap().pane;
    let pending = pane.swap.pending.as_ref();
    let first = pending.map_or_else(|| pane.first_count(), |pending| pending.first);
    let listing = pane.greatest_listing + 1;
    let total = rows.len();
    rows.truncate(first);
    let listed = Reply::Listed {
        path: path.into(),
        total,
    };
    let rows = Reply::Rows {
        start: 0,
        rows,
        listing,
    };
    for reply in [listed, rows] {
        shell.receive(side, BackendEvent::Reply(reply), window, cx);
    }
}

#[gpui::test]
fn a_foreign_change_rests_the_walk_and_the_figure_catches_up(cx: &mut TestAppContext) {
    let mut rig = Rig::rested(cx, "list", 0, 1);
    for _ in 0..8 {
        rig.change();
        rig.land(1);
        rig.rests("a watched re-list must not walk it again");
        assert!(rig.drawn(), "the figure stays");
    }
    // The writes stopped, and the first walk's rest still ends on time.
    let spent = (WATCH + SETTLE) * 8;
    rig.wait(REST - spent - Duration::from_millis(1));
    assert_eq!(rig.asks(), 0);
    rig.wait(Duration::from_millis(1));
    assert_eq!(rig.asks(), 1);
    rig.done();
}

// The watch's own read, sent now instead of from its timer so its answer can beat the next frame.
fn relist(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let host = shell.panes[0].as_mut().unwrap();
    let path = host.path.clone();
    let now = host.pane.now();
    assert!(host.nav.changed(&host.pane, &path, now));
    let due = host
        .nav
        .watch
        .due
        .unwrap()
        .max(host.nav.gate.navigation_until);
    assert!(host.nav.fire_watch(&mut host.pane, &host.selected, due));
    shell.run_navigation(0, window, cx);
    assert!(shell.panes[0].as_ref().unwrap().pane.busy());
}

#[gpui::test]
fn a_walk_relists_keep_cutting_rests_with_or_without_a_busy_frame(cx: &mut TestAppContext) {
    for framed in [false, true] {
        let mut rig = Rig::walking(cx, "list", 0, 1);
        let mut asks = Vec::new();
        for _ in 0..8 {
            if framed {
                rig.change();
                rig.land(1);
            } else {
                rig.wait(WATCH);
                rig.update(|shell, window, cx| {
                    relist(shell, window, cx);
                    landing(shell, 0, "/files", folders(1, 1), window, cx);
                });
            }
            rig.wait(SETTLE);
            asks.push(rig.asks());
        }
        assert_eq!(asks, [1, 0, 0, 0, 0, 0, 0, 0], "busy frame drawn: {framed}");
        assert!(!rig.drawn(), "the blank row waits too");
        rig.wait(REST * 2);
        assert_eq!(rig.asks(), 1, "the walk runs once the rest ends");
        rig.step(Step::Reload);
        rig.land(1);
        rig.walks("a reload walks a cut row too");
        rig.done();
    }
}

#[gpui::test]
fn a_folder_whose_own_entry_changed_or_lost_its_figure_walks_at_once(cx: &mut TestAppContext) {
    let mut rig = Rig::rested(cx, "list", 0, 1);
    rig.change();
    rig.land(2);
    rig.walks("its mtime changed");
    rig.answer();
    rig.change();
    let mut rows = folders(1, 2);
    rows[0].source = Some("1:99:16877".into());
    rig.update(|shell, window, cx| landing(shell, 0, "/files", rows, window, cx));
    rig.walks("another folder took its name");
    rig.done();

    let mut rig = Rig::rested(cx, "list", 0, 1);
    rig.change();
    rig.land(1);
    rig.rests("unchanged");
    // Grid drops a figure carried over a re-list.
    rig.view(View::Grid);
    assert!(!rig.drawn());
    rig.view(View::List);
    rig.walks("it has no figure to draw");
    rig.done();
}

#[gpui::test]
fn a_rest_ending_under_a_scroll_waits_for_it_to_settle(cx: &mut TestAppContext) {
    let mut rig = Rig::rested(cx, "list", 0, FOLDERS);
    rig.change();
    rig.land(1);
    rig.rests("every drawn folder rests");
    let left = REST - WATCH - SETTLE;
    let tick = Duration::from_millis(50);
    rig.wait(left - tick);
    for step in 1..=4 {
        rig.update(|shell, _, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            host.pane.scroll_to(host.pane.row_height() * step as f32);
            cx.notify();
        });
        rig.wait(tick);
        assert_eq!(rig.asks(), 0, "nothing is asked under the scroll");
    }
    rig.wait(SETTLE);
    assert_eq!(rig.asks(), 1, "one request once it settles");
    rig.done();
}
