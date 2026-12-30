use super::*;
use crate::{
    agent::{presentation, request_presentation},
    g2::media_preview::TestRoot,
};
use gpui::{div, Context, IntoElement, Render, TestAppContext};
use std::{cell::Cell, os::unix::fs::PermissionsExt, rc::Rc};

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui::test]
fn the_sync_starts_once_and_only_after_a_presented_frame(cx: &mut TestAppContext) {
    let runs = Rc::new(Cell::new(0));
    let (_, mut cx) = cx.add_window_view(|_, _| Blank);
    cx.platform_window().enable_frame_feedback();
    cx.run_until_parked();
    let started = runs.clone();
    cx.update(|window, cx| once_presented(window, cx, move || started.set(started.get() + 1)));
    assert_eq!(runs.get(), 0, "arming the sync runs nothing");
    for _ in 0..3 {
        cx.platform_window()
            .simulate_frame_request(request_presentation());
        let terminal = cx.update(|window, _| presentation(window));
        cx.platform_window().simulate_frame_terminal(terminal);
        cx.run_until_parked();
    }
    assert_eq!(runs.get(), 1);
}

#[test]
fn the_sync_runs_the_exact_command_in_its_own_process_group() {
    let root = TestRoot::new();
    let binary = root.0.join("flea");
    let seen = root.0.join("seen");
    std::fs::write(
        &binary,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" \"$$\" \"$(ps -o pgid= -p $$ | tr -d ' ')\" > '{}'\n",
            seen.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(command(&binary).status().unwrap().success());
    let seen = std::fs::read_to_string(seen).unwrap();
    let lines: Vec<_> = seen.lines().collect();
    assert_eq!(lines[0], "--icons sync");
    assert_eq!(lines[1], lines[2], "the run leads its own process group");
}

#[test]
fn a_desktop_without_the_omarchy_helper_starts_no_process() {
    let root = TestRoot::new();
    let path = root.0.as_os_str().to_owned();
    assert!(!on_path(&path));
    std::fs::write(root.0.join(HELPER), "").unwrap();
    assert!(on_path(&path));
}
