use super::*;

#[gpui::test]
fn plate_keys_load_the_next_plate_and_keep_the_old_frame_until_it_lands(cx: &mut TestAppContext) {
    let (h, lines) = open(cx, Surface::QuickLook, true);
    load(cx, h, "/p/kit.3mf", "/c/kit.3d", "3mf");
    assert!(with(cx, h, |v, cx| v.act("plateNext", cx)));
    let t = token(cx, h);
    assert_eq!(
        lines.0.borrow().last().cloned(),
        Some(format!(
            r#"{{"c":"model3d","slot":"look","token":{t},"path":"/p/kit.3mf","plate":1}}"#
        ))
    );
    assert!(with(cx, h, |v, _| v.live.borrow().model.is_some()));
    assert!(with(cx, h, |v, cx| v
        .on_line(&ready("look", t, "/c/kit.3d", "3mf", ""), cx)));
    cx.run_until_parked();
    assert_eq!(with(cx, h, |v, _| v.bar()).unwrap().chosen, 1);
}

#[gpui::test]
fn a_print_opens_at_its_last_layer_and_the_page_keys_step_it(cx: &mut TestAppContext) {
    let (h, _) = open(cx, Surface::QuickLook, true);
    load(cx, h, "/p/benchy.gcode", "/c/print.3d", "gcode");
    frame(cx, h);
    assert_eq!(
        with(cx, h, |v, _| v
            .live
            .borrow()
            .viewer
            .as_ref()
            .and_then(|v| v.layer)),
        Some(239)
    );
    assert!(with(cx, h, |v, cx| v.act("pageDown", cx)));
    assert_eq!(
        with(cx, h, |v, _| v
            .live
            .borrow()
            .viewer
            .as_ref()
            .and_then(|v| v.layer)),
        Some(238)
    );
    assert!(!with(cx, h, |v, cx| v.act("wireframe", cx)));
    assert_eq!(
        with(cx, h, |v, _| v.bar()).unwrap().fact.as_deref(),
        Some("1 h 12 min")
    );
}
