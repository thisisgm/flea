//! Text fields own selection while buttons and chips own held presses.
use super::*;

#[gpui::test]
fn cohesion_network_press_capability_follows_the_painted_control(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = open(Rc::new(Recorder::default()), cx);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.network_add(0, window, cx)));
    frame(&mut cx);
    let state = flea::jsondoc::parse(&call(&shell, "cohesionControls", &[], &mut cx)).unwrap();
    let controls = state.get("controls").unwrap().as_array().unwrap();
    assert!(controls.iter().any(|row| {
        row.get("kind").and_then(flea::jsondoc::Json::as_str) == Some("DialogField")
    }));
    for control in controls {
        let text = control.get("kind").and_then(flea::jsondoc::Json::as_str) == Some("DialogField");
        assert_eq!(
            control
                .get("pressLive")
                .and_then(flea::jsondoc::Json::as_bool),
            Some(!text),
            "{control:?}"
        );
    }
}

#[gpui::test]
fn cohesion_network_lists_the_remember_box_for_a_named_smb_login(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = open(Rc::new(Recorder::default()), cx);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.network_add(0, window, cx)));
    let card = shell.update(&mut cx, |shell, _| shell.network().unwrap().card.clone());
    for (user, shown) in [("", false), ("gm", true)] {
        card.update(&mut cx, |card, cx| {
            card.model.form.user = user.into();
            card.changed(cx);
        });
        frame(&mut cx);
        let state = flea::jsondoc::parse(&call(&shell, "cohesionControls", &[], &mut cx)).unwrap();
        let controls = state.get("controls").unwrap().as_array().unwrap();
        let listed = controls.iter().any(|row| {
            row.get("name").and_then(flea::jsondoc::Json::as_str) == Some("Remember")
                && row.get("kind").and_then(flea::jsondoc::Json::as_str) == Some("CheckBox")
        });
        assert_eq!(listed, shown, "user {user:?}");
    }
}
