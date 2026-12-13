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
    assert!(guard.propose(order, &visible, &sizes));
    guard.sent();
    guard.landed(true, visible.rows.len());
    assert!(!guard.propose(order, &visible, &sizes));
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
    let mut folders = host.nav.folders.borrow_mut();
    folders.remember_sort = true;
    folders.global = DESCENDING;
    drop(folders);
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
            let first = shell.panes[0].as_ref().unwrap().pane.first_count();
            assert_eq!(sent[0].get("first").and_then(|value| value.as_f64()), Some(first as f64));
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
fn monotonic_batches_and_gated_inversions_take_distinct_paths(cx: &mut TestAppContext) {
    for (editing, rename_pending, pointer_held) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                mount_listing(shell, window, cx);
                let gated = editing || rename_pending || pointer_held;
                if editing || rename_pending {
                    assert!(shell.rename_open(0, 0, window, cx));
                    let edit = shell.rename.edit.as_mut().unwrap();
                    edit.entry.editing = editing;
                    edit.pending = rename_pending.then(|| "/files/draft".into());
                    shell.rename_sync_gate(window, cx);
                }
                if pointer_held {
                    shell.hold_pointer(0, true, window, cx);
                }
                let first = if gated { 10 } else { 100 };
                sized(shell, 3, 0, first, window, cx);
                sized(shell, 3, 1, 50, window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert!(!host.sizes.dir_sizes().has_pending());
                assert_eq!(
                    (
                        host.nav.gate.editing,
                        host.nav.gate.rename_pending,
                        host.nav.gate.pointer_held
                    ),
                    (editing, rename_pending, pointer_held)
                );
                assert!(sorts(&mut lines).is_empty());
                if editing || rename_pending {
                    shell.rename.edit = None;
                    shell.rename_sync_gate(window, cx);
                }
                if pointer_held {
                    shell.hold_pointer(0, false, window, cx);
                }
                let sent = sorts(&mut lines);
                assert_eq!(sent.len(), usize::from(gated));
                if gated {
                    assert_eq!(
                        sent[0].get("anchor").and_then(|value| value.as_str()),
                        Some("/files/small")
                    );
                }
            });
        });
    }
}

#[test]
fn expanded_outline_keeps_sibling_history_across_depths_and_hidden_buckets() {
    let names = [
        ("A", 10),
        ("A/x", 5),
        ("A/x/leaf", 2),
        ("A/y", 30),
        ("A/.hidden", 400),
        ("B", 90),
        (".H1", 6),
        (".H2", 7),
    ];
    let held = Held {
        rows: names.iter().map(|(name, _)| row(name, true, 0)).collect(),
        ..Default::default()
    };
    for desc in [true, false] {
        let order = SizeOrder {
            order: Order { desc, ..DESCENDING },
            folders_first: true,
            group_by_kind: false,
            hidden_last: true,
        };
        let mut sizes = DirSizes::default();
        let bytes = |value| if desc { value } else { 500 - value };
        for (index, (_, value)) in names.iter().enumerate() {
            sizes.remember(
                index,
                Size {
                    bytes: bytes(*value),
                    partial: true,
                },
                CAP,
            );
        }
        assert_eq!(
            order.inversions(&held, &sizes).collect::<Vec<_>>(),
            [
                [("A/x", bytes(5)), ("A/y", bytes(30))],
                [("A", bytes(10)), ("B", bytes(90))],
                [(".H1", bytes(6)), (".H2", bytes(7))],
            ]
        );
    }
}

#[test]
fn only_sent_and_landed_attempts_suppress_pairs_with_a_fixed_capacity() {
    let order = SizeOrder {
        order: DESCENDING,
        folders_first: false,
        group_by_kind: false,
        hidden_last: false,
    };
    let mut guard = Guard::default();
    let sizes = DirSizes::default();
    let batch_rows = |batch| {
        [
            row(&format!("small-{batch}"), false, 1),
            row("large", false, 9),
        ]
    };
    let window = |batch| Held {
        rows: batch_rows(batch).into(),
        ..Default::default()
    };
    assert!(guard.propose(order, &window(0), &sizes));
    assert!(guard.attempted.is_empty() && guard.in_flight.is_empty());
    guard.sent();
    guard.abandon(false);
    assert!(guard.propose(order, &window(0), &sizes));
    for batch in 0..=CAP {
        assert!(guard.propose(order, &window(batch), &sizes));
        guard.sent();
        guard.landed(true, window(batch).rows.len());
    }
    assert_eq!(guard.attempted.len(), CAP);
    assert_eq!(guard.fifo.len(), CAP);
    assert!(guard.propose(order, &window(0), &sizes));
    assert!(!guard.propose(order, &window(CAP), &sizes));
    let rows = (1..=CAP + 1).flat_map(batch_rows).collect();
    assert!(guard.propose(
        order,
        &Held {
            rows,
            ..Default::default()
        },
        &sizes
    ));
    assert_eq!(
        guard.proposed,
        [[(format!("small-{}", CAP + 1), 1), ("large".into(), 9)]]
    );
}

#[test]
fn persistent_inversions_beyond_the_batch_cap_do_not_cycle() {
    let held = Held {
        rows: (0..CAP + 2)
            .map(|index| row(&format!("file-{index}"), false, index as u64))
            .collect(),
        ..Held::default()
    };
    let order = SizeOrder {
        order: DESCENDING,
        folders_first: false,
        group_by_kind: false,
        hidden_last: false,
    };
    let mut guard = Guard::default();
    let sizes = DirSizes::default();
    for expected in [CAP, 1] {
        guard.owed = true;
        assert!(guard.propose(order, &held, &sizes));
        assert_eq!(guard.proposed.len(), expected);
        guard.sent();
        guard.landed(true, held.rows.len());
    }
    guard.owed = true;
    assert!(!guard.propose(order, &held, &sizes));
}

#[path = "sizes_settle_tests.rs"]
mod settle;

#[path = "sizes_retry_tests.rs"]
mod retry;

#[path = "sizes_live_input_tests.rs"]
mod live_input;
