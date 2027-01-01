//! Round 7 Hungarian 500x720 and 520x720 text-20 singleton two-line reflow tests in Places and Search.
use super::narrow_tests::{boxes_differ_in_ink, hidden_ids, tokyo_theme};
use super::r5_hu_tests::shipped_hu_catalog;
use super::r6_tests::make_places_json;
use super::*;
use crate::g2::settings_pages::{Panel, SettingsView};
use crate::list::bench;
use gpui::{px, size, Modifiers};
use std::borrow::Cow;

const WORK_ID: &str = "partuuid:aaaa1111-2222-3333-4444-555566667777";
const WORK_ROW: &str = "hiddenDevice:partuuid:aaaa1111-2222-3333-4444-555566667777";
const SECOND_ID: &str = "partuuid:bbbb1111-2222-3333-4444-555566667777";
const SECOND_ROW: &str = "hiddenDevice:partuuid:bbbb1111-2222-3333-4444-555566667777";

fn assert_singleton_reflow_bounds(view: &SettingsView, row_id: &str, ctx: &str) {
    let l = view
        .probe
        .bounds(&format!("{row_id}:label"))
        .expect("label bounds");
    let lm = view
        .probe
        .bounds(&format!("{row_id}:label:mask"))
        .expect("label mask");
    let s = view
        .probe
        .bounds(&format!("{row_id}:show"))
        .expect("show bounds");
    let sc = view
        .probe
        .clipped(&format!("{row_id}:show"))
        .expect("clipped show");
    assert!(
        f32::from(l.size.width) >= 60. && l.right() <= lm.right() + px(0.5),
        "{ctx}: singleton label {l:?} must carry full identifiable width (>= 60 dp) inside {lm:?}"
    );
    assert!(
        s.top() >= l.bottom() - px(1.)
            && f32::from(sc.size.width) >= 24.
            && f32::from(sc.size.height) >= 24.
            && (f32::from(sc.size.width) - f32::from(s.size.width)).abs() <= 0.5,
        "{ctx}: Show button {s:?} (clipped {sc:?}) must reflow cleanly below label {l:?} inside clip"
    );
}

fn capture_hu_singleton(
    app: &mut gpui::TestAppContext,
    hu: &Arc<flea::i18n::I18n>,
    width: f32,
    places: &str,
    query: Option<&str>,
    row_id: &str,
) -> (image::RgbaImage, gpui::Bounds<gpui::Pixels>) {
    let doc = flea::jsondoc::parse(&format!(r#"{{"places":{places}}}"#)).unwrap();
    let store = Box::new(crate::window::settings::SessionStore {
        document: doc,
        patches: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
    });
    let hu_c = Arc::clone(hu);
    let win = crate::test_window::open_headless(app, size(px(width), px(720.)), |window, cx| {
        window.set_scale_factor(1.);
        let mut panel = Panel::new(store, crate::g2::settings_pages::Facts::default(), hu_c);
        panel.show_section("places");
        cx.new(|cx| {
            let mut view = SettingsView::new(panel, cx);
            view.typeface = bench::bench_typeface().at_base(20);
            if let Some(q) = query {
                view.panel.key("/", "/", false);
                for ch in q.chars() {
                    let s = ch.to_string();
                    view.panel.key(&s, &s, false);
                }
            } else {
                view.panel.side = crate::g2::settings_pages::panel::Side::Rail;
            }
            window.focus(&view.focus, cx);
            view
        })
    })
    .unwrap();
    for _ in 0..3 {
        app.run_until_parked();
        if query.is_none() {
            win.update(app, |view, _, _| {
                let idx = view.panel.rows.iter().position(|r| r.id == row_id).unwrap();
                view.panel.cursor = idx;
                view.panel.reveal();
            })
            .unwrap();
        }
        app.update_window(win.into(), |_, window, cx| {
            window.activate_window();
            window.refresh();
            window.draw(cx);
        })
        .unwrap();
    }
    let img = crate::test_window::capture(app, win.into()).unwrap();
    let label_box = win
        .update(app, |view, _, _| {
            assert_singleton_reflow_bounds(
                view,
                row_id,
                &format!("hu {width} search={}", query.is_some()),
            );
            view.probe.clipped(&format!("{row_id}:label")).unwrap()
        })
        .unwrap();
    (img, label_box)
}

pub(super) fn open_hu_shell_at(
    cx: &mut TestAppContext,
    hu: &Arc<flea::i18n::I18n>,
    width: f32,
    places: &str,
    scroll_row: Option<&str>,
    search_keys: Option<&str>,
) -> (Entity<Shell>, VisualTestContext) {
    let (shell, _service, mut vcx) = root_with(cx, places, MULTI_DRIVE);
    vcx.simulate_resize(size(px(width), px(720.)));
    vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.change_settings(
                flea::jsondoc::parse(r#"{"display":{"textSize":{"mode":20}}}"#).unwrap(),
                window,
                cx,
            );
            let rev = shell.locale.revision + 1;
            shell.apply_locale(
                crate::window::locale::Snapshot {
                    revision: rev,
                    catalog: Arc::clone(hu),
                },
                cx,
            );
        });
    });
    open_places_settings(&shell, &mut vcx);
    vcx.update(|_, cx| {
        let panel = shell.read(cx).settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            if let Some(target) = scroll_row {
                let idx = view.panel.rows.iter().position(|r| r.id == target).unwrap();
                view.panel.cursor = idx;
                view.panel.reveal();
            }
            cx.notify();
        });
    });
    native_frames(&mut vcx);
    if let Some(keys) = search_keys {
        vcx.simulate_keystrokes(keys);
        native_frames(&mut vcx);
    }
    (shell, vcx)
}

fn assert_singleton_visual_identifiable(query: Option<&str>) {
    let theme = tokyo_theme();
    let (_dir, hu) = shipped_hu_catalog();
    let mut app = crate::test_window::headless();
    app.update(|cx| {
        cx.set_global(theme);
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    for width in [500., 520.] {
        let work_places = make_places_json(&[(WORK_ID, "WorkSSD")]);
        let other_places = make_places_json(&[(WORK_ID, "WorkVol")]);
        let (img_a, box_a) =
            capture_hu_singleton(&mut app, &hu, width, &work_places, query, WORK_ROW);
        let (img_b, box_b) =
            capture_hu_singleton(&mut app, &hu, width, &other_places, query, WORK_ROW);
        let scale = img_a.width() as f32 / width;
        // Two different singleton names on identical ground must differ in rendered ink (not both "\u{2026}").
        let mut diffs = 0usize;
        let x0 = (f32::from(box_a.left()) * scale).floor().max(0.) as u32;
        let y0 = (f32::from(box_a.top()) * scale).floor().max(0.) as u32;
        let x1 = (f32::from(box_a.right().min(box_b.right())) * scale)
            .ceil()
            .min(img_a.width() as f32) as u32;
        let y1 = (f32::from(box_a.bottom().min(box_b.bottom())) * scale)
            .ceil()
            .min(img_a.height() as f32) as u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let [ar, ag, ab, _] = img_a.get_pixel(x, y).0;
                let [br, bg, bb, _] = img_b.get_pixel(x, y).0;
                if ar.abs_diff(br) > 8 || ag.abs_diff(bg) > 8 || ab.abs_diff(bb) > 8 {
                    diffs += 1;
                }
            }
        }
        assert!(
            diffs > 0,
            "hu {width} search={}: lone WorkSSD vs WorkVol must render identifying name ink, not bare ellipsis",
            query.is_some()
        );
        // Sanity check that WorkSSD label itself contains non-background ink pixels.
        assert!(
            boxes_differ_in_ink(&img_a, box_a, gpui::Bounds::default(), scale) > 0,
            "hu {width}: WorkSSD label box must have non-zero area"
        );
    }
}

#[test]
fn hungarian_500_and_520_t20_singleton_places_renders_identifiable_name_and_show_bounds() {
    assert_singleton_visual_identifiable(None);
}

#[test]
fn hungarian_500_and_520_t20_singleton_search_renders_identifiable_name_and_show_bounds() {
    assert_singleton_visual_identifiable(Some("Work"));
}

fn assert_pair_to_singleton_restore(cx: &mut TestAppContext, search_keys: Option<&str>) {
    let (_dir, hu) = shipped_hu_catalog();
    let pair = make_places_json(&[(WORK_ID, "WorkSSD"), (SECOND_ID, "WorkMedia")]);
    for width in [500., 520.] {
        let scroll = search_keys.is_none().then_some(SECOND_ROW);
        let (shell, mut vcx) = open_hu_shell_at(cx, &hu, width, &pair, scroll, search_keys);
        let second_pt = shell.read_with(&vcx, |shell, cx| {
            let view = shell.settings.panel.as_ref().unwrap().read(cx);
            assert_singleton_reflow_bounds(
                view,
                SECOND_ROW,
                &format!("pair-before {width} search={}", search_keys.is_some()),
            );
            view.probe
                .clipped(&format!("{SECOND_ROW}:show"))
                .unwrap()
                .center()
        });
        vcx.simulate_click(second_pt, Modifiers::none());
        native_frames(&mut vcx);
        assert_eq!(hidden_ids(&shell, &vcx), vec![WORK_ID.to_owned()]);

        // Remaining lone WorkSSD must stay cleanly reflowed with identifiable name + valid Show bounds.
        let work_pt = shell.read_with(&vcx, |shell, cx| {
            let view = shell.settings.panel.as_ref().unwrap().read(cx);
            assert_singleton_reflow_bounds(
                view,
                WORK_ROW,
                &format!(
                    "singleton-after-restore {width} search={}",
                    search_keys.is_some()
                ),
            );
            view.probe
                .clipped(&format!("{WORK_ROW}:show"))
                .unwrap()
                .center()
        });
        vcx.simulate_click(work_pt, Modifiers::none());
        native_frames(&mut vcx);
        assert!(hidden_ids(&shell, &vcx).is_empty());
        shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn hungarian_500_and_520_t20_pair_to_singleton_places_restores_exact_ids(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    assert_pair_to_singleton_restore(cx, None);
}

#[gpui::test]
fn hungarian_500_and_520_t20_pair_to_singleton_search_restores_exact_ids(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    assert_pair_to_singleton_restore(cx, Some("/ W o r k"));
}
