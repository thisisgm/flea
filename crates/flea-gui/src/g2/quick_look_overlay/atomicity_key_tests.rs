use super::*;

#[gpui::test]
fn warm_quick_look_key_dispatch_never_reads_file_identity_on_the_ui_thread(
    cx: &mut TestAppContext,
) {
    use crate::{
        backend::Backend, preview_quality::reuse::IDENTITY_READS, state::tests::shell_with,
    };
    use flea::protocol::{Reply, RowFacts};

    let root = Root::new();
    let path = root.0.join("warm.png");
    image::RgbImage::new(16, 16).save(&path).unwrap();
    let directory = root.0.to_str().unwrap();
    let key = cache::Key::read(&path, (16, 16)).unwrap();
    let shape = Shape {
        kind: State::Image,
        known: true,
        w: 16.,
        h: 16.,
        orient: 1,
    };
    let image = Arc::new(RenderImage::from_bgra(16, 16, vec![255; 16 * 16 * 4]).unwrap());
    let (backend, _lines) = Backend::test_lines();
    let (shell, mut cx) = cx.add_window_view(|_, cx| {
        let mut shell = shell_with(backend, cx);
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        *pane = crate::pane::Pane::new(directory.into(), 620.);
        pane.receive(Reply::Listed {
            path: directory.into(),
            total: 1,
        })
        .unwrap();
        pane.receive(Reply::Rows {
            start: 0,
            listing: 1,
            rows: vec![RowFacts {
                name: "warm.png".into(),
                icon: "image-png".into(),
                mode: 0o100644,
                ..Default::default()
            }],
        })
        .unwrap();
        shell
    });
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell.open_quick_look(0, window, cx));
            let view = shell.quick_look.as_ref().unwrap().view.clone();
            view.update(cx, |look, cx| {
                let profile = super::backdrop::analyze(&image);
                look.keep_raster(key, image, profile, Some(shape), cx);
                look.close(cx);
            });
            shell.keyboard.context = flea::keys::Context::Listing;
            let before = IDENTITY_READS.get();
            shell.run_key_action("preview", Default::default(), false, false, window, cx);
            assert!(shell.quick_look_open(cx));
            assert_eq!(
                IDENTITY_READS.get(),
                before,
                "Space did filesystem work on the UI thread"
            );
        });
    });
}
