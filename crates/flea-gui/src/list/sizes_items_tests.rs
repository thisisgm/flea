//! Issue #533: item-count mode formats 1st-level counts, skips recursive walks, and switches live.
use super::*;
use crate::{
    backend::{list_line, Backend},
    columns::cache,
    navigation::{folder_state::Order, Listing},
    row::format::{size_text, Words},
    state::tests::shell_with,
};
use flea::{
    jsondoc::parse as parse_json,
    protocol::{Reply as ProtoReply, RowFacts},
};
use gpui::{px, size, AppContext, TestAppContext};

fn dir_row(name: &str, inline: Option<u64>) -> RowFacts {
    RowFacts {
        name: name.into(),
        dir: true,
        inline,
        ..RowFacts::default()
    }
}

#[test]
fn size_text_formats_item_counts_pluralized_unknown_and_partial() {
    let words = Words::default();
    let folder = dir_row("src", None);
    let cases = [
        (None, "\u{b7}"),
        (Some(Size::items(0, false)), "0 items"),
        (Some(Size::items(1, false)), "1 item"),
        (Some(Size::items(12, false)), "12 items"),
        (Some(Size::items(0, true)), ""),
        (Some(Size::items(5, true)), ">5 items"),
    ];
    for (walk, expected) in cases {
        assert_eq!(size_text(&folder, walk, &words), expected);
        assert_eq!(cache::size_text(&folder, walk, &words), expected);
    }

    let de = Words::from_catalog(&crate::row::fit_tests::catalog("de"));
    assert_eq!(
        size_text(&folder, Some(Size::items(1, false)), &de),
        "1 Element"
    );
    assert_eq!(
        size_text(&folder, Some(Size::items(4, false)), &de),
        "4 Elemente"
    );
    assert_eq!(
        size_text(&folder, Some(Size::items(0, true)), &de),
        de.unknown_size
    );

    let ru = Words::from_catalog(&crate::row::fit_tests::catalog("ru"));
    assert_eq!(
        size_text(&folder, Some(Size::items(1, false)), &ru),
        "1 элемент"
    );
    assert_eq!(
        size_text(&folder, Some(Size::items(2, false)), &ru),
        "2 элемента"
    );
    assert_eq!(
        size_text(&folder, Some(Size::items(5, false)), &ru),
        "5 элементов"
    );
}

#[test]
fn parse_distinguishes_bytes_and_items_and_list_line_carries_items_mode() {
    let items_doc =
        parse_json(r#"{"t":"dirsized","listing":7,"row":2,"items":12,"partial":false,"ms":0.125}"#)
            .unwrap();
    let Some(Reply::Sized {
        listing, row, size, ..
    }) = parse(&items_doc).unwrap()
    else {
        panic!("expected Sized reply");
    };
    assert_eq!(listing, Some(7));
    assert_eq!(row, 2);
    assert_eq!(size, Size::items(12, false));
    assert_eq!(size.byte_count(), None);
    assert_eq!(size.mode(), FolderSize::Items);

    let mut listing = Listing {
        path: "/tmp".into(),
        first: 40,
        hidden: false,
        want_changed: false,
        order: Order {
            key: "size",
            desc: true,
        },
        folders_first: true,
        group_by_kind: false,
        hidden_last: false,
        folder_size: FolderSize::Size,
        select: None,
        request: None,
    };
    assert!(!list_line(&listing).contains("folderSize"));
    listing.folder_size = FolderSize::Items;
    assert!(list_line(&listing).contains(r#""folderSize":"items""#));
}

#[gpui::test]
fn items_mode_skips_inlined_bytes_rejects_mismatched_replies_and_excludes_selection_bytes(
    cx: &mut TestAppContext,
) {
    let (backend, _rx) = Backend::test_channel();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.simulate_resize(size(px(640.), px(400.)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            shell.launch.settings.data = parse_json(r#"{"folderSize":"items"}"#).unwrap();
            let host = shell.panes[0].as_mut().unwrap();
            host.pane = crate::pane::Pane::new("/fx/items".into(), 646.);
            host.pane
                .receive(ProtoReply::Listed {
                    path: "/fx/items".into(),
                    total: 2,
                })
                .unwrap();
            host.pane
                .receive(ProtoReply::Rows {
                    start: 0,
                    listing: 3,
                    rows: vec![dir_row("alpha", Some(9999)), dir_row("beta", None)],
                })
                .unwrap();
            host.changed(&shell.locale);
            shell.settle_list_sizes(window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            assert_eq!(host.sizes.mode, FolderSize::Items);
            // Inline recursive byte size must NOT populate item-count mode.
            assert_eq!(host.sizes.sizes.size_for(0), None);

            // Simulate waiting on row 0 and receiving a stale byte reply vs a valid item reply.
            host.sizes.waiting.push(0);
            let stale = Reply::Sized {
                listing: Some(3),
                row: 0,
                size: Size::bytes(4096, false),
                took: std::time::Duration::ZERO,
            };
            assert_eq!(shell.list_details(0, stale, cx), None);
            let valid = Reply::Sized {
                listing: Some(3),
                row: 0,
                size: Size::items(12, false),
                took: std::time::Duration::ZERO,
            };
            assert_eq!(shell.list_details(0, valid, cx), Some(false));
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.sizes.sizes.size_for(0), Some(Size::items(12, false)));
            // Status bar selection byte helper must NOT treat 12 items as 12 bytes.
            assert_eq!(host.sizes.walked(3, 0), None);
        });
    });
}

#[gpui::test]
fn live_switch_sends_mode_items_and_relist_carries_counts(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.simulate_resize(size(px(640.), px(400.)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            host.pane = crate::pane::Pane::new("/fx/live".into(), 646.);
            host.pane
                .receive(ProtoReply::Listed {
                    path: "/fx/live".into(),
                    total: 1,
                })
                .unwrap();
            host.pane
                .receive(ProtoReply::Rows {
                    start: 0,
                    listing: 3,
                    rows: vec![dir_row("alpha", None)],
                })
                .unwrap();
            host.changed(&shell.locale);
            host.sizes.class = Some(("/fx/live".into(), String::new()));
            host.sizes.sizes.remember(0, Size::bytes(2048, false), CAP);
            host.list
                .borrow_mut()
                .view
                .folder_size(3, 0, Size::bytes(2048, false));

            // Switch live from total size to item count.
            let next = parse_json(r#"{"folderSize":"items"}"#).unwrap();
            shell.apply_settings(next, window, cx);
            shell.settle_list_sizes(window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            assert_eq!(host.sizes.mode, FolderSize::Items);
            assert_eq!(host.sizes.sizes.size_for(0), None);
            assert_eq!(host.list.borrow().view.walked_for(3, 0), None);

            // Answer with 7 items, then simulate an in-place relist: provisional count carries with zero flicker.
            host.sizes.waiting.push(0);
            assert_eq!(
                shell.list_details(
                    0,
                    Reply::Sized {
                        listing: Some(3),
                        row: 0,
                        size: Size::items(7, false),
                        took: std::time::Duration::ZERO,
                    },
                    cx,
                ),
                Some(false)
            );
            let host = shell.panes[0].as_mut().unwrap();
            assert_eq!(host.sizes.sizes.size_for(0), Some(Size::items(7, false)));
            host.pane
                .receive(ProtoReply::Listed {
                    path: "/fx/live".into(),
                    total: 1,
                })
                .unwrap();
            host.pane
                .receive(ProtoReply::Rows {
                    start: 0,
                    listing: 4,
                    rows: vec![dir_row("alpha", None)],
                })
                .unwrap();
            shell.settle_list_sizes(window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(
                host.sizes.sizes.size_for(0),
                Some(Size::items(7, false)),
                "in-place relist carries provisional item count with zero flicker"
            );
            // Verify wire serialization for diritems emits mode:"items" and never plain recursive dirsize.
            host.backend
                .as_ref()
                .unwrap()
                .rows(
                    "diritems",
                    RowAction {
                        listing: 4,
                        rows: vec![0],
                    },
                )
                .unwrap();
            let emitted: Vec<String> = std::iter::from_fn(&mut lines).collect();
            assert!(
                emitted
                    .iter()
                    .any(|line| line == r#"{"c":"dirsize","mode":"items","listing":4,"rows":[0]}"#),
                "expected mode:items wire command, got {emitted:?}"
            );
            assert!(
                !emitted
                    .iter()
                    .any(|line| line.starts_with(r#"{"c":"dirsize","listing":"#)),
                "items mode must never send plain recursive dirsize: {emitted:?}"
            );
            host.backend
                .as_ref()
                .unwrap()
                .rows(
                    "diritems_hidden",
                    RowAction {
                        listing: 4,
                        rows: vec![0],
                    },
                )
                .unwrap();
            let hidden_emitted: Vec<String> = std::iter::from_fn(&mut lines).collect();
            assert!(
                hidden_emitted.iter().any(|line| {
                    line == r#"{"c":"dirsize","mode":"items","hidden":true,"listing":4,"rows":[0]}"#
                }),
                "expected hidden:true wire command, got {hidden_emitted:?}"
            );
        });
    });
}
