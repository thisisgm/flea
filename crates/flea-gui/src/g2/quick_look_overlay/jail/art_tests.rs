//! A document's picture over the wire: a request or an answer outside the caps is refused.
use super::*;
use crate::g2::quick_look_overlay::jail::{self, worker::sealed_memfd};
use image::Delay;
use std::io::Write;

const ASK: Ask = Ask {
    scale: 2.,
    pixels: 16_777_216,
    vector: false,
};

#[test]
fn a_request_reads_back_and_one_outside_the_caps_does_not() {
    assert_eq!(ASK.bytes(), [b'A', 0, 0, 0, 64, 0, 0, 0, 1]);
    let vector = Ask {
        vector: true,
        ..ASK
    };
    for ask in [ASK, vector] {
        assert_eq!(Ask::parse(&ask.bytes()), Some(ask));
        assert!(
            wire::parse_request(&ask.bytes()).is_none(),
            "no picture mode"
        );
    }
    for scale in [0., -1., f32::NAN, f32::INFINITY, 9.] {
        assert_eq!(Ask::parse(&Ask { scale, ..ASK }.bytes()), None, "{scale}");
    }
    for pixels in [0, u32::MAX] {
        assert_eq!(Ask::parse(&Ask { pixels, ..ASK }.bytes()), None, "{pixels}");
    }
    assert_eq!(
        Ask::parse(&wire::request(wire::Mode::First, (65, 65))),
        None
    );
}

#[test]
fn a_picture_crosses_the_wire_whole() {
    let mut bytes = Vec::new();
    let source = image::RgbaImage::from_fn(40, 10, |x, y| image::Rgba([x as u8, y as u8, 3, 255]));
    source
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    let file = sealed_memfd(|memfd| memfd.write_all(&bytes).ok()).unwrap();
    std::io::Seek::rewind(&mut &file).unwrap();
    let (image, natural) = jail::picture(&file, ASK).expect("it draws");
    assert_eq!(natural, (40., 10.));
    assert_eq!(&image.as_bytes(0).unwrap()[4 * 41..][..4], [3, 1, 1, 255]);
    let text = sealed_memfd(|memfd| memfd.write_all(b"no picture").ok()).unwrap();
    std::io::Seek::rewind(&mut &text).unwrap();
    assert!(jail::picture(&text, ASK).is_none());
}

#[test]
fn an_answer_outside_the_caps_is_refused() {
    let heard = |natural: (f32, f32), size: (u32, u32)| {
        let (mine, theirs) = fdpass::pair().unwrap();
        let bytes = vec![0; size.0 as usize * size.1 as usize * 4];
        let view = wire::View {
            size,
            delay: Delay::from_numer_denom_ms(0, 1),
            bytes: &bytes,
        };
        let mut answer = [DRAWN; ASK_BYTES];
        answer[1..5].copy_from_slice(&natural.0.to_le_bytes());
        answer[5..].copy_from_slice(&natural.1.to_le_bytes());
        send_frames(theirs.as_raw_fd(), &[view], &answer).unwrap();
        receive(&mine)
    };
    assert!(heard((8., 8.), (2, 2)).is_some());
    for natural in [(f32::NAN, 1.), (0., 1.), (1., f32::INFINITY)] {
        assert!(heard(natural, (2, 2)).is_none(), "{natural:?}");
    }
    assert!(
        heard((8., 8.), (MAX_EDGE + 1, 1)).is_none(),
        "past the edge cap"
    );
    assert!(
        heard((8., 8.), (MAX_EDGE, 4_200)).is_none(),
        "past the held cap"
    );
    let (mine, theirs) = fdpass::pair().unwrap();
    drop(theirs);
    assert!(receive(&mine).is_none(), "a worker that went away");
}
