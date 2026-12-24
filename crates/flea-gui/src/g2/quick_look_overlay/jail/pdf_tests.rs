//! The PDF session's wire: a question or an answer that is not exactly one the other side makes is refused.
use super::*;

#[test]
fn a_question_reads_back_and_nothing_else_does() {
    for ask in [
        Ask::Size { page: 0 },
        Ask::Render {
            page: 2,
            width: 800,
        },
        Ask::Text { page: u32::MAX },
    ] {
        assert_eq!(Ask::parse(&ask.bytes()), Some(ask));
    }
    let render = Ask::Render {
        page: 2,
        width: 800,
    }
    .bytes();
    assert_eq!(render, [b'R', 2, 0, 0, 0, 32, 3, 0, 0]);
    for bad in [
        &render[..8],
        b"R",
        b"X\0\0\0\0\0\0\0\0",
        b"R\0\0\0\0\0\0\0\0",
        b"S\0\0\0\0\x01\0\0\0",
    ] {
        assert_eq!(Ask::parse(bad), None, "{bad:?}");
    }
    assert!(
        wire::parse_request(SESSION).is_none(),
        "a session is no picture"
    );
}

#[test]
fn a_page_size_is_finite_and_not_negative() {
    let answer = |w: f64, h: f64| [w.to_le_bytes(), h.to_le_bytes()].concat();
    assert_eq!(parse_size(&answer(612., 792.)), Some((612., 792.)));
    for (w, h) in [(f64::NAN, 1.), (1., f64::INFINITY), (-1., 1.)] {
        assert_eq!(parse_size(&answer(w, h)), None);
    }
    assert_eq!(parse_size(&answer(1., 1.)[..15]), None);
}

fn sealed_text(page: &PageText) -> File {
    sealed_memfd(|memfd| memfd.write_all(&text_bytes(page)).ok()).unwrap()
}

#[test]
fn a_page_of_text_reads_back_and_a_lying_one_is_refused() {
    let side = |x1: f64| Rectangle {
        x1,
        y1: 1.,
        x2: 2.,
        y2: 3.,
    };
    let page = |text: &str, boxes: Vec<Rectangle>| PageText {
        text: text.into(),
        points: (100., 50.),
        boxes,
    };
    let read = read_text(&sealed_text(&page("né", vec![side(0.), side(4.)]))).unwrap();
    assert_eq!((read.text.as_str(), read.points), ("né", (100., 50.)));
    assert_eq!((read.boxes.len(), read.boxes[1].x1), (2, 4.));
    assert!(
        read_text(&sealed_text(&page("né", vec![]))).is_some(),
        "text without boxes"
    );
    for (lie, page) in [
        ("one box for two letters", page("né", vec![side(0.)])),
        ("a box that is no number", page("n", vec![side(f64::NAN)])),
        ("no text", page("", vec![])),
        (
            "no page",
            PageText {
                points: (0., 50.),
                ..page("n", vec![])
            },
        ),
    ] {
        assert!(read_text(&sealed_text(&page)).is_none(), "{lie}");
    }
    let whole = text_bytes(&page("né", vec![side(0.), side(4.)]));
    for cut in [0, 23, 25, whole.len() - 1] {
        let memfd = sealed_memfd(|memfd| memfd.write_all(&whole[..cut]).ok()).unwrap();
        assert!(read_text(&memfd).is_none(), "cut at {cut}");
    }
}

#[test]
fn the_warm_page_draws() {
    let memfd = sealed_memfd(|memfd| memfd.write_all(WARM_PDF).ok()).unwrap();
    let page = Document::open_file(memfd).unwrap().render(0, 64).unwrap();
    assert!(
        page.bgra.iter().any(|byte| *byte < 128),
        "its letters are there"
    );
}
