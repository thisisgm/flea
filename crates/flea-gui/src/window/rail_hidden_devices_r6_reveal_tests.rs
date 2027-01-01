//! Clipped two-line reflowed caption scroll-reveal pointer guard tests in Places and Settings search.
use super::narrow_tests::hidden_ids;
use super::r5_hu_tests::shipped_hu_catalog;
use super::*;
use crate::list::bench;
use gpui::{px, size, Modifiers};

fn make_hu_scrollable_hidden(count: usize) -> (String, String, String) {
    let mut items = Vec::with_capacity(count);
    for i in 0..count {
        items.push(format!(
            r#"{{"id":"partuuid:{i:08x}-89ab-cdef-0123-456789abcdef","label":"Backup"}}"#
        ));
    }
    let target_id = format!("partuuid:{:08x}-89ab-cdef-0123-456789abcdef", count - 1);
    let sibling_id = format!("partuuid:{:08x}-89ab-cdef-0123-456789abcdef", count - 2);
    let places = format!(
        r#"{{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":[{}]}}"#,
        items.join(",")
    );
    (places, target_id, sibling_id)
}

#[gpui::test]
fn clipped_two_line_caption_reveals_on_first_pointer_click_then_restores_on_second(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (_dir, hu) = shipped_hu_catalog();
    let (places, target_id, sibling_id) = make_hu_scrollable_hidden(12);
    let target_row = format!("hiddenDevice:{target_id}");
    let show_key = format!("{target_row}:show");
    let disambig_key = format!("{target_row}:disambig");

    // 1. Places pane: scroll target two-line row so only top 44 dp shows (Show visible, caption clipped).
    let (shell, _service, mut vcx) = root_with(cx, &places, MULTI_DRIVE);
    vcx.simulate_resize(size(px(560.), px(720.)));
    shell.update(&mut vcx, |shell, cx| {
        let rev = shell.locale.revision + 1;
        shell.apply_locale(
            crate::window::locale::Snapshot {
                revision: rev,
                catalog: Arc::clone(&hu),
            },
            cx,
        );
    });
    open_places_settings(&shell, &mut vcx);
    vcx.update(|_, cx| {
        let panel = shell.read(cx).settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            view.typeface = bench::bench_typeface().at_base(20);
            cx.notify();
        });
    });
    native_frames(&mut vcx);

    vcx.update(|_, cx| {
        let panel = shell.read(cx).settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            let idx = view
                .panel
                .rows
                .iter()
                .position(|r| r.id == target_row)
                .unwrap();
            let heights = view.panel.heights();
            assert!(
                heights[idx] >= 68.,
                "expected two-line row height >= 68 dp, got {}",
                heights[idx]
            );
            let row_top: f32 = heights.iter().take(idx).sum();
            let viewport_h = view.panel.pane.1;
            view.panel.scroll = (row_top + 44. - viewport_h).max(0.);
            cx.notify();
        });
    });
    native_frames(&mut vcx);

    let first_click_pt = shell.read_with(&vcx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        let show_clipped = view.probe.clipped(&show_key).expect("clipped Show");
        assert!(
            f32::from(show_clipped.size.height) >= 24.,
            "Show button must stay >= 24 dp visible, got {:?}",
            show_clipped.size.height
        );
        let cap_full = view.probe.bounds(&disambig_key).expect("caption bounds");
        let cap_clipped = view.probe.clipped(&disambig_key).expect("clipped caption");
        assert!(
            cap_clipped.size.height < cap_full.size.height - px(1.),
            "caption must be clipped below viewport before first click: full={cap_full:?} clipped={cap_clipped:?}"
        );
        show_clipped.center()
    });

    // First click reveals the two-line row without restoring either hidden ID.
    vcx.simulate_click(first_click_pt, Modifiers::none());
    native_frames(&mut vcx);
    assert_eq!(
        hidden_ids(&shell, &vcx).len(),
        12,
        "places: first click with clipped caption must reveal without removing any hidden record"
    );
    let second_click_pt = shell.read_with(&vcx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        let cap_full = view.probe.bounds(&disambig_key).expect("caption bounds");
        let cap_clipped = view.probe.clipped(&disambig_key).expect("clipped caption");
        assert!(
            cap_clipped.size.height >= cap_full.size.height - px(0.5),
            "places: first click must scroll caption fully into view: full={cap_full:?} clipped={cap_clipped:?}"
        );
        view.probe.clipped(&show_key).unwrap().center()
    });

    // Second click now restores ONLY the intended ID while retaining its sibling.
    vcx.simulate_click(second_click_pt, Modifiers::none());
    native_frames(&mut vcx);
    let after = hidden_ids(&shell, &vcx);
    assert_eq!(after.len(), 11);
    assert!(!after.contains(&target_id));
    assert!(after.contains(&sibling_id));
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());

    // 2. Scrollable Settings search list: same two-click reveal-then-restore contract.
    let (shell, _service, mut scx) = root_with(cx, &places, MULTI_DRIVE);
    scx.simulate_resize(size(px(560.), px(720.)));
    shell.update(&mut scx, |shell, cx| {
        let rev = shell.locale.revision + 1;
        shell.apply_locale(
            crate::window::locale::Snapshot {
                revision: rev,
                catalog: Arc::clone(&hu),
            },
            cx,
        );
    });
    open_places_settings(&shell, &mut scx);
    scx.update(|_, cx| {
        let panel = shell.read(cx).settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            view.typeface = bench::bench_typeface().at_base(20);
            cx.notify();
        });
    });
    native_frames(&mut scx);
    scx.simulate_keystrokes("/ B a c k u p");
    native_frames(&mut scx);

    scx.update(|_, cx| {
        let panel = shell.read(cx).settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            let clip = view.probe.bounds("pane-clip").expect("pane-clip");
            let row_b = view
                .probe
                .bounds(&format!("row:{target_row}"))
                .expect("search target row bounds");
            let row_top = f32::from(row_b.top() - clip.top()) + view.panel.results_scroll;
            let viewport_h = f32::from(clip.size.height);
            assert!(
                f32::from(row_b.size.height) >= 68.,
                "search: expected two-line row height >= 68 dp, got {:?}",
                row_b.size.height
            );
            view.panel.results_scroll = (row_top + 44. - viewport_h).max(0.);
            cx.notify();
        });
    });
    native_frames(&mut scx);

    let first_search_pt = shell.read_with(&scx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        let show_clipped = view.probe.clipped(&show_key).expect("search clipped Show");
        assert!(f32::from(show_clipped.size.height) >= 24.);
        let cap_full = view.probe.bounds(&disambig_key).expect("search caption");
        let cap_clipped = view
            .probe
            .clipped(&disambig_key)
            .expect("search clipped caption");
        assert!(
            cap_clipped.size.height < cap_full.size.height - px(1.),
            "search: caption must be clipped before first click: full={cap_full:?} clipped={cap_clipped:?}"
        );
        show_clipped.center()
    });

    scx.simulate_click(first_search_pt, Modifiers::none());
    native_frames(&mut scx);
    assert_eq!(
        hidden_ids(&shell, &scx).len(),
        12,
        "search: first click with clipped caption must reveal without removing any hidden record"
    );
    let second_search_pt = shell.read_with(&scx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        let cap_full = view.probe.bounds(&disambig_key).expect("search caption");
        let cap_clipped = view
            .probe
            .clipped(&disambig_key)
            .expect("search clipped caption");
        assert!(
            cap_clipped.size.height >= cap_full.size.height - px(0.5),
            "search: first click must scroll caption fully into view: full={cap_full:?} clipped={cap_clipped:?}"
        );
        view.probe.clipped(&show_key).unwrap().center()
    });

    scx.simulate_click(second_search_pt, Modifiers::none());
    native_frames(&mut scx);
    let after = hidden_ids(&shell, &scx);
    assert_eq!(after.len(), 11);
    assert!(!after.contains(&target_id));
    assert!(after.contains(&sibling_id));
    shell.update(&mut scx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn places_redraw_runs_hidden_layout_once_and_search_skips_places_layouts(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let places = super::r6_tests::make_places_json(super::r6_tests::TIE_CASES[1].entries);
    let (shell, _service, mut vcx) = root_with(cx, &places, MULTI_DRIVE);
    vcx.simulate_resize(size(px(560.), px(720.)));
    open_places_settings(&shell, &mut vcx);

    let assert_passes = |vcx: &mut VisualTestContext, expected: usize, msg: &str| {
        vcx.update(|window, cx| {
            let panel = shell.read(cx).settings.panel.clone().unwrap();
            panel.update(cx, |view, cx| {
                view.hidden_layout_passes.set(0);
                cx.notify();
            });
            window.refresh();
            window.draw(cx);
            assert_eq!(panel.read(cx).hidden_layout_passes.get(), expected, "{msg}");
        });
    };

    assert_passes(
        &mut vcx,
        1,
        "Places redraw must compute hidden layouts once",
    );

    vcx.simulate_keystrokes("/ S h o w space h i d d e n");
    native_frames(&mut vcx);
    assert_passes(
        &mut vcx,
        0,
        "Search without hidden-device hits must skip Places hidden layouts",
    );

    vcx.simulate_keystrokes("escape");
    native_frames(&mut vcx);
    vcx.simulate_keystrokes("/ A r c h i v e");
    native_frames(&mut vcx);
    assert_passes(
        &mut vcx,
        1,
        "Search with hidden-device hits must compute hidden layouts once",
    );
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
}

#[test]
fn exclusive_hu_temp_dir_skips_preexisting_collision_and_preserves_sentinel() {
    use super::r5_hu_tests::{HuCatalogDir, HU_DIR_MARKER};
    let prefix = format!("flea-hu-scratch-{}", std::process::id());
    let scratch = HuCatalogDir::create_in(&std::env::temp_dir(), &prefix, 0);
    let preexisting = scratch.path().join("collide-0");
    std::fs::create_dir(&preexisting).unwrap();
    let sentinel = preexisting.join("sentinel.txt");
    std::fs::write(&sentinel, "keep-me").unwrap();

    let created_path = {
        let owned = HuCatalogDir::create_in(scratch.path(), "collide", 0);
        assert_ne!(owned.path(), preexisting);
        assert!(owned.path().join(HU_DIR_MARKER).is_file());
        assert_eq!(std::fs::read_to_string(&sentinel).unwrap(), "keep-me");
        owned.path().to_path_buf()
    };
    assert!(
        !created_path.exists(),
        "owned exclusive dir must be removed on drop"
    );
    assert_eq!(
        std::fs::read_to_string(&sentinel).unwrap(),
        "keep-me",
        "pre-existing colliding dir sentinel must survive untouched"
    );
}
