use super::*;

#[gpui::test]
fn quick_look_pdf_state_reads_painted_controls_and_surface(cx: &mut TestAppContext) {
    use super::super::quick_look_body_tests::{mounted, open_kind};
    use crate::{
        g2::doc_preview::render::{without_threads, Reply},
        window::u07_tests::{read, reply},
    };
    use flea::jsondoc::{self, Json};
    use std::{sync::Arc, time::Duration};

    let (shell, mut cx, _requests, _script) = mounted(cx);
    without_threads(|| open_kind(&shell, &mut cx, "book.pdf"));
    let Some(Body::Doc(doc)) = body(&shell, &mut cx) else {
        panic!("PDF mounted")
    };
    let View::Pdf(pdf) = doc.view else {
        panic!("PDF view")
    };
    pdf.update(&mut cx, |pdf, cx| {
        let doc = pdf.surface.doc.expect("idle open dispatches doc id");
        pdf.surface.set_fitted(380., 500.);
        pdf.surface.set_frame(380., 500., 1., 9.);
        let sizes = vec![(612., 792.); 3];
        pdf.surface.reply(
            Reply::Opened {
                doc,
                sizes,
                read: 3,
            },
            0,
        );
        let image = Arc::new(gpui::RenderImage::from_bgra(2, 2, vec![255; 16]).unwrap());
        let width = pdf.surface.render_width;
        let rendered = Reply::Rendered {
            doc,
            page: 0,
            width,
            image,
            took: Duration::ZERO,
        };
        pdf.surface.reply(rendered, 0);
        cx.notify();
    });
    draw(&mut cx);
    let state = reply(&shell, &mut cx, "pdfState", &["true"]);
    assert_eq!(state.code, 0, "{}", state.stderr);
    let state = jsondoc::parse(&state.stdout).unwrap();
    assert_eq!(state.get("pages").and_then(Json::as_f64), Some(3.));
    assert_eq!(state.get("control").and_then(Json::as_f64), Some(-1.));
    let controls = state.get("controls").and_then(Json::as_array).unwrap();
    assert_eq!(controls.len(), 6);
    assert_eq!(
        controls[0].get("enabled").and_then(Json::as_bool),
        Some(false)
    );
    let centre = controls[1].get("centre").and_then(Json::as_str).unwrap();
    let expected = cx.debug_bounds("pv1-strip-1").unwrap().center();
    let (x, y) = (f32::from(expected.x).round(), f32::from(expected.y).round());
    assert_eq!(centre, format!("{x} {y}"));
    assert!(!read(&shell, &mut cx, "previewSurfaceRect", &[]).is_empty());
    cx.simulate_keystrokes("tab");
    draw(&mut cx);
    let state = jsondoc::parse(&read(&shell, &mut cx, "pdfState", &["true"])).unwrap();
    assert_eq!(state.get("control").and_then(Json::as_f64), Some(1.));
    let ring = state.get("controls").and_then(Json::as_array).unwrap()[1].get("ring");
    assert_eq!(ring.and_then(Json::as_bool), Some(true));
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    assert_eq!(read(&shell, &mut cx, "pdfState", &["true"]), "null");
    assert_eq!(read(&shell, &mut cx, "previewSurfaceRect", &[]), "");
    close(&shell, &mut cx);
}
