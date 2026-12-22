//! EY-548: the chooser draws its bands, rail, field and buttons at Flea's text size, as v0.3.12's chooser does.
use super::ipc::PickerGeometry;
use super::process::Line;
use super::tests::fixture::{fixture, Fixture};
use flea::jsondoc::{self, Json};
use gpui::{px, size, TestAppContext};

fn check_heights(f: &mut Fixture<'_>, bar: f32, ratio: f32) {
    let body =
        f.cx.update(|window, cx| f32::from(crate::list::Typeface::for_window(window, cx).body));
    let button = crate::controls::button_height(body);
    let answers = (59. * ratio).round().max(button + 1.);
    for (selector, expected) in [
        ("picker-title-band", bar),
        ("picker-back", bar),
        ("picker-path-slot", bar),
        ("pk2-header", bar),
        ("picker-status-band", bar),
        ("picker-answers-band", answers),
        ("pk1-filename", button),
        ("picker-new-folder", button),
        ("picker-rail-row-0", (29. * ratio).round()),
    ] {
        let bounds =
            f.cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is drawn"));
        assert_eq!(bounds.size.height, px(expected), "{selector}");
    }
}

// Installs Omarchy's fonts and Flea's stored text size as the chooser's launch does, then draws a fresh frame.
fn install(f: &mut Fixture<'_>, settings: &str) -> u32 {
    let base = f.cx.update(|window, cx| {
        let fonts = crate::presentation::Fonts::from_sources("", "", "DejaVu Sans Mono".into());
        let settings: Json = jsondoc::parse(settings).unwrap();
        cx.set_global(fonts.typeface(&settings));
        let base = fonts.base;
        cx.set_global(fonts);
        window.refresh();
        base
    });
    f.cx.run_until_parked();
    f.read(|picker| picker.drawn.arm());
    f.cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    base
}

#[gpui::test]
fn fix_picker_2b_save_chooser_follows_flea_text_size(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/d","name":"sa-d3-new.txt"}"#,
        None,
    );
    f.cx.simulate_resize(size(px(1100.), px(700.)));
    f.listing
        .say(Line::Reply(r#"{"t":"listed","n":0,"path":"/d"}"#.into()));
    f.cx.run_until_parked();
    let base = install(&mut f, "{}");
    check_heights(&mut f, (30. * base as f32 / 14.).round(), 1.);
    install(&mut f, r#"{"display":{"textSize":{"mode":14}}}"#);
    check_heights(&mut f, 30., 14. / base as f32);
    install(&mut f, r#"{"display":{"textSize":{"mode":20}}}"#);
    check_heights(&mut f, 43., 20. / base as f32);
    let members = f.read(|picker| picker.drawn.snapshot_members());
    assert!(
        members.contains(r#""body":20,"#),
        "the chooser's body type is 20 px: {members}"
    );
}
