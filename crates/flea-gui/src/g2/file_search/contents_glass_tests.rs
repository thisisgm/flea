//! The filename ink used by the Contents block painter.
use super::{frame, held, open, real_cx};
use crate::window::glass::{producers, test_glassy};
use gpui::Hsla;
use std::cell::Cell;

thread_local! {
    static NAME_INK: Cell<Option<Hsla>> = const { Cell::new(None) };
}

pub(in crate::g2::file_search) fn record_name_ink(ink: Hsla) {
    NAME_INK.set(Some(ink));
}

#[test]
fn contents_glassy_lifts_the_filename_ink() {
    let mut cx = real_cx();
    let (handle, _) = open(&mut cx, held(1), 1.);
    let lifted = handle
        .update(&mut cx, |_, window, cx| {
            let theme = test_glassy(window, cx, "background='#1a1b26'\nforeground='#838bb1'");
            let lifted = producers::chrome_theme(window, cx).foreground;
            assert_ne!(lifted, theme.foreground);
            lifted
        })
        .unwrap();
    NAME_INK.set(None);
    frame(&mut cx, handle, 0.);
    assert_eq!(NAME_INK.take(), Some(lifted), "painted Contents filename");
}
