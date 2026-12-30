use super::*;

#[gpui::test]
fn a_folder_refused_on_its_way_back_never_closes_a_newer_tag_place(cx: &mut TestAppContext) {
    let root = std::env::var("HOME").expect("HOME");
    let (shell, mut cx) = dual(cx, "default", ["/left", "/right"], 0);
    let before = stacks(&shell, &mut cx);
    cx.simulate_keystrokes(KEY);
    refuses(&shell, &mut cx, 0);
    assert_eq!(asked(&shell, &mut cx), ["/left", "/right"], "it goes back");
    tag(&shell, &mut cx, 0);
    refused(&shell, &mut cx, 0, "/left");
    assert!(searches(&shell, &mut cx, 0));
    found(&shell, &mut cx, 0, &root);
    assert!(searches(&shell, &mut cx, 0));
    step(&shell, &mut cx, 0, Step::Back);
    assert_eq!(asked(&shell, &mut cx), ["/left", "/right"]);
    assert_eq!(stacks(&shell, &mut cx), before);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

// A dying backend closes its pane's search, which is no choice of the user's either.
#[gpui::test]
fn a_right_backend_that_dies_under_a_tag_place_gives_the_left_folder_back(cx: &mut TestAppContext) {
    let root = std::env::var("HOME").expect("HOME");
    for newer in [false, true] {
        let (shell, mut cx) = dual(cx, "default", ["/left", "/right"], 0);
        let before = stacks(&shell, &mut cx);
        if newer {
            cx.simulate_keystrokes(KEY);
        }
        tag(&shell, &mut cx, 1);
        found(&shell, &mut cx, 1, &root);
        if !newer {
            cx.simulate_keystrokes(KEY);
        }
        assert_eq!(asked_on(&shell, &mut cx, 0), "/right");
        let failure = Failure {
            key: "window.backend_reader",
            detail: "fixture EOF".into(),
        };
        says(&shell, &mut cx, 1, Event::Failed(failure));
        assert_eq!(asked_on(&shell, &mut cx, 0), "/left");
        says(&shell, &mut cx, 1, Event::Drained);
        late(&shell, &mut cx, 0, "/right");
        lands(&shell, &mut cx, 0, "/left");
        assert!(!swapping(&shell, &mut cx));
        assert_eq!(stacks(&shell, &mut cx), before);
        shell.update(&mut cx, |shell, _| {
            let right = shell.panes[1].as_ref().unwrap();
            assert!(right.stopped && right.restarts.is_empty());
            shell.stop_for_app_quit()
        });
    }
}
