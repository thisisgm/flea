//! Reading Trash… holds back until the opening has waited `delay::SHOW_AFTER_MS`; a faster answer never draws it.
use super::{
    join_tests::{answer, call, draw, root, shell},
    presentation::Stage,
};
use crate::{feedback::delay::SHOW_AFTER_MS, list::bench::real_cx};
use gpui::{TestAppContext, WindowHandle};
use std::time::Duration;

const ROW: &str = r#", "total":1,"start":0,"present":["trash:///alpha"],"rows":[{"uri":"trash:///alpha","original":"/private/alpha.txt","identity":"alpha-identity"}]"#;

fn open(cx: &mut TestAppContext) -> WindowHandle<crate::window::root::Root> {
    let window = root(cx);
    shell(cx, window, |shell, window, cx| {
        shell.mount_trash(window, cx);
        shell
            .trash
            .as_ref()
            .unwrap()
            .pane
            .update(cx, |pane, _| pane.monitor_start = None);
        shell.trash_action("openTrash", window, cx);
    });
    window
}

fn step(cx: &mut TestAppContext, window: WindowHandle<crate::window::root::Root>, ms: u64) {
    cx.advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
    draw(cx, window);
}

// The stage and whether the drawn frame holds Reading Trash….
fn seen(cx: &mut TestAppContext, window: WindowHandle<crate::window::root::Root>) -> (Stage, bool) {
    let stage = shell(cx, window, |shell, _, _| {
        shell.trash.as_ref().unwrap().presentation.stage
    });
    let drawn = gpui::VisualTestContext::from_window(window.into(), cx)
        .debug_bounds("trash-empty-line")
        .is_some();
    (stage, drawn)
}

#[test]
fn a_trash_that_answers_inside_the_delay_never_draws_reading_trash() {
    let mut cx = real_cx();
    let window = open(&mut cx);
    step(&mut cx, window, 200);
    assert_eq!(seen(&mut cx, window), (Stage::Holding, false));
    answer(&mut cx, window, "list", ROW);
    answer(&mut cx, window, "summary", r#", "bytes":6,"partial":false"#);
    draw(&mut cx, window);
    assert_eq!(seen(&mut cx, window), (Stage::Ready, false));
    assert!(
        !call(&mut cx, window, "trashRowCentre", &["0"]).is_empty(),
        "rows that land before the delay wait for no minimum"
    );
}

#[test]
fn reading_trash_draws_at_the_delay_and_never_before() {
    let mut cx = real_cx();
    let window = open(&mut cx);
    step(&mut cx, window, SHOW_AFTER_MS - 1);
    assert_eq!(seen(&mut cx, window), (Stage::Holding, false));
    step(&mut cx, window, 1);
    assert_eq!(seen(&mut cx, window), (Stage::Loading, true));
}

#[test]
fn loading_to_closed_records_one_closed_frame_and_skips_steady_state_closed_frames() {
    use gpui::{FrameOutcome, FrameTerminal, PresentationTime, RequestFrameOptions};

    let mut cx = real_cx();
    let window = open(&mut cx);
    let shell_entity = shell(&mut cx, window, |_, _, cx| cx.entity());
    let mut vcx = gpui::VisualTestContext::from_window(window.into(), &cx);
    vcx.platform_window().enable_frame_feedback();
    vcx.run_until_parked();
    let submit_and_present = |vcx: &mut gpui::VisualTestContext| {
        let before = vcx.update(|window, _| window.presented_frames().unwrap().committed);
        vcx.platform_window()
            .simulate_frame_request(RequestFrameOptions {
                require_presentation: true,
                ..Default::default()
            });
        vcx.run_until_parked();
        let id = vcx.update(|window, _| window.presented_frames().unwrap().committed);
        assert!(id > before, "frame submission must issue a receipt");
        vcx.platform_window()
            .simulate_frame_terminal(FrameTerminal {
                frame_id: id,
                outcome: FrameOutcome::Presented(PresentationTime {
                    timestamp: None,
                    clock_id: None,
                }),
            });
        vcx.run_until_parked();
    };

    // Advance past the delay so Trash enters Stage::Loading and presents one loading frame.
    vcx.advance_clock(Duration::from_millis(SHOW_AFTER_MS));
    vcx.run_until_parked();
    submit_and_present(&mut vcx);
    shell_entity.read_with(&vcx, |shell, _| {
        let presentation = &shell.trash.as_ref().unwrap().presentation;
        assert_eq!(presentation.stage, Stage::Loading);
        assert_eq!(presentation.loading_frames, 1);
    });

    // Close Trash right after the Loading frame and present the underlying folder frame.
    shell_entity.update_in(&mut vcx, |shell, window, cx| {
        shell.drop_trash(0, window, cx);
        cx.notify();
    });
    submit_and_present(&mut vcx);
    shell_entity.read_with(&vcx, |shell, _| {
        let presentation = &shell.trash.as_ref().unwrap().presentation;
        assert_eq!(presentation.stage, Stage::Closed);
        assert_eq!(
            presentation.loading_frames, 1,
            "folder frame after Loading -> Closed must not reuse Loading and increment loading_frames"
        );
    });

    // Steady-state closed folder frames must record nothing once the Closed transition is drained.
    for round in 0..2 {
        shell_entity.update(&mut vcx, |_, cx| cx.notify());
        submit_and_present(&mut vcx);
        shell_entity.read_with(&vcx, |shell, _| {
            let presentation = &shell.trash.as_ref().unwrap().presentation;
            assert_eq!(presentation.loading_frames, 1, "round {round}");
            assert!(
                presentation.frames.is_empty(),
                "steady-state closed frame {round} must not push extra records"
            );
        });
    }
}
