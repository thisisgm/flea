use super::*;
use crate::{backend::Backend, navigation::sort::Size, state::tests::shell_with};
use flea::protocol::{Reply as PaneReply, RowFacts};
use gpui::{AppContext, TestAppContext};

const PATH: &str = "/files";
const DESCENDING: Order = Order {
    key: "size",
    desc: true,
};

fn row(name: &str, dir: bool, size: u64) -> RowFacts {
    RowFacts {
        name: name.into(),
        dir,
        size,
        source: Some(format!("1:{size}:16384")),
        ..RowFacts::default()
    }
}

#[test]
fn size_order_checks_known_neighbors_within_each_partition() {
    let held = Held {
        start: 12,
        rows: vec![
            row("small", true, 1),
            row("unanswered", true, 70),
            row("large", false, 100),
        ],
        ..Default::default()
    };
    let mut sizes = DirSizes::default();
    sizes.applied(&[13]);
    let mut order = SizeOrder {
        order: DESCENDING,
        folders_first: false,
        group_by_kind: false,
        hidden_last: false,
    };
    assert_eq!(order.inversions(&held, &sizes).count(), 0);
    sizes.remember(
        12,
        Size {
            bytes: 20,
            partial: false,
        },
        CAP,
    );
    assert_eq!(
        order.inversions(&held, &sizes).next(),
        Some([("small", 20), ("large", 100)])
    );
    order.order.desc = false;
    assert_eq!(order.inversions(&held, &sizes).count(), 0);
    order.order.desc = true;
    order.folders_first = true;
    assert_eq!(order.inversions(&held, &sizes).count(), 0);
    order.folders_first = false;
    order.group_by_kind = true;
    assert_eq!(order.inversions(&held, &sizes).count(), 0);
    let visible = Held {
        rows: vec![row("small", true, 1), row(".large", true, 100)],
        ..held
    };
    sizes.remember(
        13,
        Size {
            bytes: 100,
            partial: true,
        },
        CAP,
    );
    assert_eq!(order.inversions(&visible, &sizes).count(), 1);
    order.hidden_last = true;
    assert_eq!(order.inversions(&visible, &sizes).count(), 0);
    order.hidden_last = false;
    let mut guard = Guard::default();
    assert!(guard.remember_inversions(order, &visible, &sizes));
    assert!(!guard.remember_inversions(order, &visible, &sizes));
    sizes.remember(
        13,
        Size {
            bytes: 20,
            partial: true,
        },
        CAP,
    );
    assert_eq!(
        order.inversions(&visible, &sizes).count(),
        0,
        "equal sizes keep backend ties"
    );
    order.order.desc = false;
    sizes.remember(
        13,
        Size {
            bytes: 4,
            partial: false,
        },
        CAP,
    );
    assert_eq!(
        order.inversions(&visible, &sizes).next(),
        Some([("small", 20), (".large", 4)])
    );
}

fn mount_listing(shell: &mut Shell, window: &Window, cx: &mut Context<Shell>) {
    let host = shell.panes[0].as_mut().unwrap();
    host.pane = crate::pane::Pane::new(PATH.into(), 620.);
    host.nav.order = DESCENDING;
    host.nav.folders.borrow_mut().remember_sort = true;
    host.pane
        .receive(PaneReply::Listed {
            path: PATH.into(),
            total: 2,
        })
        .unwrap();
    host.pane
        .receive(PaneReply::Rows {
            start: 0,
            listing: 3,
            rows: vec![row("small", true, 1), row("large", true, 2)],
        })
        .unwrap();
    host.changed(&shell.locale);
    host.nav
        .after_reply(&mut host.pane, PATH, &mut host.selected);
    mark_waiting(shell, window, cx);
}

fn mark_waiting(shell: &mut Shell, window: &Window, cx: &mut Context<Shell>) {
    shell.settle_list_sizes(window, cx);
    let host = shell.panes[0].as_mut().unwrap();
    host.sizes.waiting.extend([0, 1]);
    host.sizes.sizes.applied(&[0, 1]);
}

fn sized(
    shell: &mut Shell,
    listing: usize,
    row: usize,
    bytes: u64,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let line = format!(
        r#"{{"t":"dirsized","listing":{listing},"row":{row},"bytes":{bytes},"partial":true}}"#
    );
    shell.receive(0, Backend::test_reply_line(&line), window, cx);
}

fn sorts(lines: &mut impl FnMut() -> Option<String>) -> Vec<flea::jsondoc::Json> {
    std::iter::from_fn(lines)
        .map(|text| flea::jsondoc::parse(&text).unwrap())
        .filter(|line| line.get("c").and_then(|c| c.as_str()) == Some("sort"))
        .collect()
}

#[gpui::test]
fn a_finished_size_batch_resorts_once_and_keeps_cursor_and_mark(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            shell.panes[0].as_mut().unwrap().selected.push(0);
            let settings = shell.launch.settings.data.clone();
            sized(shell, 3, 0, 10, window, cx);
            assert!(sorts(&mut lines).is_empty());
            assert!(shell.panes[0].as_ref().unwrap().sizes.dir_sizes().has_pending());
            sized(shell, 3, 1, 90, window, cx);
            let sent = sorts(&mut lines);
            assert_eq!(sent.len(), 1);
            assert_eq!(sent[0].get("by").and_then(|value| value.as_str()), Some("size"));
            assert_eq!(sent[0].get("desc").and_then(|value| value.as_bool()), Some(true));
            assert_eq!(sent[0].get("anchor").and_then(|value| value.as_str()), Some("/files/small"));
            assert_eq!(shell.panes[0].as_ref().unwrap().selected, [0]);
            for reply in [
                r#"{"t":"listed","path":"/files","n":2,"anchor":"/files/small","anchorIndex":1}"#,
                r#"{"t":"rows","start":0,"listing":4,"rows":[{"n":"large","d":true,"s":2,"m":0,"p":16384,"i":"folder"},{"n":"small","d":true,"s":1,"m":0,"p":16384,"i":"folder"}]}"#,
            ] {
                shell.receive(0, Backend::test_reply_line(reply), window, cx);
            }
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.held.listing, 4);
            assert_eq!(host.pane.cursor, 1);
            assert_eq!(host.selected, [1]);
            assert_eq!(host.nav.writer.borrow().sort_writes(), 0);
            assert_eq!(shell.launch.settings.data.get("folderSorts"), settings.get("folderSorts"));
            mark_waiting(shell, window, cx);
            sized(shell, 4, 0, 90, window, cx);
            sized(shell, 4, 1, 10, window, cx);
            assert!(sorts(&mut lines).is_empty());
        });
    });
}

#[gpui::test]
fn monotonic_and_rename_owned_size_batches_never_resort(cx: &mut TestAppContext) {
    for (editing, rename_pending) in [(false, false), (true, false), (false, true)] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                mount_listing(shell, window, cx);
                if editing || rename_pending {
                    assert!(shell.rename_open(0, 0, window, cx));
                    let edit = shell.rename.edit.as_mut().unwrap();
                    edit.entry.editing = editing;
                    edit.pending = rename_pending.then(|| "/files/draft".into());
                }
                let first = if editing || rename_pending { 10 } else { 100 };
                sized(shell, 3, 0, first, window, cx);
                sized(shell, 3, 1, 50, window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert!(!host.sizes.dir_sizes().has_pending());
                assert_eq!(
                    (host.nav.gate.editing, host.nav.gate.rename_pending),
                    (editing, rename_pending)
                );
                assert!(sorts(&mut lines).is_empty());
            });
        });
    }
}
