use super::*;

#[gpui::test]
fn the_window_opens_with_the_callers_title(cx: &mut TestAppContext) {
    let root = Root::new();
    let launch = launch::PickLaunch::resolve(
        Some(r#"{"title":"Attach files"}"#),
        &root.reply().to_string_lossy(),
        Some("/home/t"),
    )
    .unwrap();
    let children = Children {
        checks: Box::new(Fake::new()),
        listing: Box::new(Fake::new()),
    };
    let window = crate::test_window::opened(cx, |cx| launch::open(launch, locale(), children, cx))
        .expect("the picker window opens");
    let visual = VisualTestContext::from_window(window.into(), cx);
    assert_eq!(visual.window_title().as_deref(), Some("Attach files"));
    let location = window
        .update(cx, |picker, _, _| picker.listing.location.clone())
        .unwrap();
    assert_eq!(
        location, "/home/t",
        "a request without a folder opens on home"
    );
}

#[test]
fn a_launch_needs_a_request_and_a_reply_path() {
    assert_eq!(
        launch::PickLaunch::resolve(None, "/r", None),
        Err("picker.portal.no_request")
    );
    assert_eq!(
        launch::PickLaunch::resolve(Some(""), "/r", None),
        Err("picker.portal.no_request")
    );
    assert_eq!(
        launch::PickLaunch::resolve(Some("{}"), "", None),
        Err("picker.portal.no_reply")
    );
    let launch = launch::PickLaunch::resolve(Some("not json"), "/r", Some("")).unwrap();
    assert_eq!(
        (launch.req.mode, launch.home.as_str()),
        (logic::Mode::Open, "/")
    );
}

// Review g2-pk1-r1-1 and r1-3: the reviewer's repro tests as given.
#[gpui::test]
fn rev_pk1_r1_a_backend_that_cannot_start_keeps_the_window_answerable(cx: &mut TestAppContext) {
    let missing = || {
        Box::new(process::PickerProcess::start(std::process::Command::new(
            "/nonexistent/flea-rev-pk1",
        ))) as Box<dyn PickerChild>
    };
    let mut f = fixture(
        cx,
        "{}",
        Some(Children {
            checks: missing(),
            listing: missing(),
        }),
    );
    f.settle(|f| f.read(Picker::backend_unavailable));
    f.cx.run_until_parked();
    assert_eq!(
        (f.exits.get(), f.written()),
        (0, None),
        "the window left with no reply before anyone answered"
    );
}

#[gpui::test]
fn rev_pk1_r1_a_refused_answer_button_does_nothing_when_clicked(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"directory":true}"#, None);
    f.update(|picker, cx| {
        picker.listing.location = "/d".into();
        cx.notify();
    });
    f.cx.run_until_parked();
    assert!(
        !f.read(Picker::can_accept),
        "Choose folder is drawn refused while the listing loads"
    );
    let size = f.cx.update(|window, _| window.viewport_size());
    let at = gpui::point(size.width - gpui::px(30.), size.height - gpui::px(57.));
    f.cx.simulate_click(at, gpui::Modifiers::none());
    f.cx.run_until_parked();
    let refused = f.checks.sent();
    assert!(
        refused.is_empty(),
        "a press on the refused button asked the backend {refused:?}"
    );
    f.update(|picker, cx| {
        picker.listing.state = "ready";
        cx.notify();
    });
    f.cx.run_until_parked();
    f.cx.simulate_click(at, gpui::Modifiers::none());
    f.cx.run_until_parked();
    let live = f.checks.sent();
    assert!(
        !live.is_empty(),
        "control: the click must land on the answer button"
    );
}
