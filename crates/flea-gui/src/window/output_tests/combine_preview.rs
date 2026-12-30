//! Combine borrows the listing's decoded images through the production Shell join.
use super::*;
use crate::g2::print_convert::model::Action;
use flea::ui_logic_print_convert::{output::Kind, selection::Source};
use std::time::Duration;

#[gpui::test]
fn vf_look_combine_receives_held_images_and_late_thumbnail_answers(cx: &mut TestAppContext) {
    let (backend, mut requests) = Backend::test_lines();
    let handle = open(cx, backend);
    shell(cx, handle, |shell, _, _| {
        hold(
            shell,
            vec![
                row("photo.png", "image-x-generic"),
                row("sunset.jpg", "image-x-generic"),
            ],
        );
    });
    frame(cx, handle);
    shell(cx, handle, |shell, window, cx| {
        shell.receive(
            0,
            Backend::test_reply_line(r#"{"t":"fsinfo","path":"/files","class":""}"#),
            window,
            cx,
        );
    });
    frame(cx, handle);
    cx.advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.run_next_frame_callbacks(cx)
    })
    .unwrap();
    frame(cx, handle);
    assert!(
        sent(&mut requests, "thumb").is_some(),
        "the real viewport requested thumbnails"
    );
    let picture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/images/transfer.png"
    );
    let answer = |row| format!(r#"{{"t":"thumbed","row":{row},"file":"{picture}","ms":3}}"#);
    shell(cx, handle, |shell, window, cx| {
        shell.receive(0, Backend::test_reply_line(&answer(0)), window, cx);
        let files = ["photo.png", "sunset.jpg"]
            .map(|name| Source {
                path: format!("/files/{name}"),
                kind: Kind::Image,
            })
            .to_vec();
        assert!(shell.open_output(0, Action::Combine, 1, files, window, cx));
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.run_next_frame_callbacks(cx)
    })
    .unwrap();
    frame(cx, handle);
    shell(cx, handle, |shell, window, cx| {
        shell.receive(0, Backend::test_reply_line(&answer(1)), window, cx);
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.run_next_frame_callbacks(cx)
    })
    .unwrap();
    frame(cx, handle);
    shell(cx, handle, |shell, _, cx| {
        let view = shell.output.view.as_ref().unwrap().read(cx);
        assert_eq!(
            view.thumbnails.len(),
            2,
            "the card must receive both held pictures"
        );
        assert_eq!(view.thumbnails[0].path, "/files/photo.png");
        assert_eq!(view.thumbnails[1].path, "/files/sunset.jpg");
        assert!(
            view.preview_has_items(),
            "the mounted preview has image geometry"
        );
    });
}

#[gpui::test]
fn combine_reorder_rebuilds_thumbnail_order_on_shell_sync(cx: &mut TestAppContext) {
    use std::sync::Arc;

    let (backend, mut requests) = Backend::test_lines();
    let handle = open(cx, backend);
    shell(cx, handle, |shell, _, _| {
        hold(
            shell,
            vec![
                row("photo.png", "image-x-generic"),
                row("sunset.jpg", "image-x-generic"),
            ],
        );
    });
    frame(cx, handle);
    shell(cx, handle, |shell, window, cx| {
        shell.receive(
            0,
            Backend::test_reply_line(r#"{"t":"fsinfo","path":"/files","class":""}"#),
            window,
            cx,
        );
    });
    frame(cx, handle);
    cx.advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.run_next_frame_callbacks(cx)
    })
    .unwrap();
    frame(cx, handle);
    assert!(sent(&mut requests, "thumb").is_some());

    let first_file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/images/transfer.png"
    );
    let second_file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/images/grid.png");
    let answer = |row, file| format!(r#"{{"t":"thumbed","row":{row},"file":"{file}","ms":3}}"#);
    shell(cx, handle, |shell, window, cx| {
        shell.receive(
            0,
            Backend::test_reply_line(&answer(0, first_file)),
            window,
            cx,
        );
        shell.receive(
            0,
            Backend::test_reply_line(&answer(1, second_file)),
            window,
            cx,
        );
        let files = ["photo.png", "sunset.jpg"]
            .map(|name| Source {
                path: format!("/files/{name}"),
                kind: Kind::Image,
            })
            .to_vec();
        assert!(shell.open_output(0, Action::Combine, 1, files, window, cx));
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.run_next_frame_callbacks(cx)
    })
    .unwrap();
    frame(cx, handle);

    let (first_img, second_img) = shell(cx, handle, |shell, _, cx| {
        let view = shell.output.view.as_ref().unwrap().read(cx);
        assert_eq!(view.thumbnails.len(), 2);
        assert_eq!(view.thumbnails[0].path, "/files/photo.png");
        assert_eq!(view.thumbnails[1].path, "/files/sunset.jpg");
        (
            Arc::clone(&view.thumbnails[0].image),
            Arc::clone(&view.thumbnails[1].image),
        )
    });
    assert!(
        !Arc::ptr_eq(&first_img, &second_img),
        "distinct PNG inputs must produce distinct thumbnail images"
    );

    shell(cx, handle, |shell, _, cx| {
        let view = shell.output.view.as_ref().unwrap().clone();
        view.update(cx, |view, cx| {
            view.model.move_image(0, 1, &view.catalog);
            cx.notify();
        });
        shell.sync_output_thumbnails(cx);
    });
    cx.run_until_parked();
    shell(cx, handle, |shell, _, cx| {
        let view = shell.output.view.as_ref().unwrap().read(cx);
        assert_eq!(view.thumbnails.len(), 2);
        assert_eq!(view.thumbnails[0].path, "/files/sunset.jpg");
        assert_eq!(view.thumbnails[1].path, "/files/photo.png");
        assert!(
            Arc::ptr_eq(&view.thumbnails[0].image, &second_img),
            "first reordered slot must carry sunset.jpg's image"
        );
        assert!(
            Arc::ptr_eq(&view.thumbnails[1].image, &first_img),
            "second reordered slot must carry photo.png's image"
        );
    });
}
