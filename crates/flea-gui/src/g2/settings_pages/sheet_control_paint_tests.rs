use super::Fixture;
use crate::controls::{control_radius, Radius};
use crate::g2::settings_pages::seams::Ink;
use crate::presentation::frame_gate::capture;
use gpui::{px, Edges, Modifiers, MouseButton};

#[test]
fn sheet_wells_and_active_thumbs_are_tonal_and_borderless() {
    let mut f = Fixture::new();
    let cx = &mut f.open.cx;
    f.open.view.update(cx, |view, cx| {
        view.corner = 14.;
        cx.notify();
    });
    let (scale, quads) = capture(cx);
    let colors =
        cx.update(|window, _| Ink::inherited(&window.text_style(), Default::default()).controls);
    for selector in ["sheet-layer-0", "sheet-filter-all"] {
        let center = cx.debug_bounds(selector).unwrap().center().scale(scale);
        for (fill, radius) in [
            (colors.segments.well, Radius::Well(3.)),
            (colors.segments.thumb, Radius::Standard),
        ] {
            let quad = quads
                .iter()
                .find(|quad| {
                    quad.background.as_solid() == Some(fill) && quad.bounds.contains(&center)
                })
                .unwrap_or_else(|| panic!("missing tonal paint for {selector}"));
            assert_eq!(quad.border_widths, Edges::all(px(0.).scale(scale)));
            assert_eq!(
                quad.corner_radii.top_left,
                px(control_radius(14., radius)).scale(scale)
            );
        }
    }
}

#[test]
fn sheet_row_buttons_use_borderless_secondary_plates() {
    let mut f = Fixture::new();
    f.search("settings");
    f.click("sheet-set-settings");
    f.press("ctrl-shift-y");
    f.search("settings");
    f.open.view.update(&mut f.open.cx, |view, cx| {
        view.corner = 14.;
        cx.notify();
    });
    f.press("down");
    assert_plate(&mut f, "sheet-reset-settings", Plate::Secondary);
    let change = f.open.cx.debug_bounds("sheet-set-settings").unwrap();
    let row = f.open.cx.debug_bounds("sheet-action-settings").unwrap();
    let (scale, quads) = capture(&mut f.open.cx);
    let ground = quads
        .iter()
        .find(|quad| quad.bounds == row.scale(scale))
        .unwrap()
        .background
        .as_solid()
        .unwrap();
    let fill = quads
        .iter()
        .find(|quad| quad.bounds == change.scale(scale))
        .unwrap()
        .background
        .as_solid()
        .unwrap();
    assert!(flea::theme::ratio(crate::palette::color(fill), crate::palette::color(ground)) > 1.15);
    assert_plate(&mut f, "sheet-set-settings", Plate::Lifted);
    f.load("[[ctrl]]\nkey = \"T\"\naction = \"none\"\nreplaces = \"openTerminal\"\n");
    f.search("terminal");
    f.click("sheet-filter-unbound");
    f.open.view.read_with(&f.open.cx, |view, _| {
        assert_eq!(view.sheet.ranked[0].action, "openTerminal");
        assert!(view.sheet.result_keys(0).is_empty());
    });
    assert_plate(&mut f, "sheet-set-openTerminal", Plate::Secondary);
}

#[test]
fn sheet_banner_buttons_distinguish_primary_and_secondary_plates() {
    let mut f = Fixture::new();
    f.open.view.update(&mut f.open.cx, |view, cx| {
        view.corner = 14.;
        cx.notify();
    });
    f.click("sheet-set-cursorDown");
    assert_plate(&mut f, "sheet-cancel", Plate::Secondary);
    f.press("ctrl-c");
    assert_plate(&mut f, "sheet-replace", Plate::Primary);
    assert_plate(&mut f, "sheet-cancel", Plate::Secondary);
}

#[derive(Clone, Copy)]
enum Plate {
    Secondary,
    Primary,
    Lifted,
}

fn assert_plate(f: &mut Fixture, id: &'static str, kind: Plate) {
    let cx = &mut f.open.cx;
    let (scale, _) = capture(cx);
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    assert!(bounds.size.height >= px(24.));
    let colors =
        cx.update(|window, _| Ink::inherited(&window.text_style(), Default::default()).controls);
    let button = bounds.scale(scale);
    let fills = match kind {
        Plate::Secondary => Some([
            colors.secondary[0],
            colors.secondary[1],
            colors.secondary[2],
        ]),
        Plate::Primary => Some(colors.primary_tint),
        Plate::Lifted => None,
    };
    for state in 0..3 {
        match state {
            0 => cx.simulate_mouse_move(gpui::point(px(1.), px(1.)), None, Modifiers::none()),
            1 => cx.simulate_mouse_move(bounds.center(), None, Modifiers::none()),
            _ => cx.simulate_mouse_down(bounds.center(), MouseButton::Left, Modifiers::none()),
        }
        let (_, quads) = capture(cx);
        let own: Vec<_> = quads.iter().filter(|quad| quad.bounds == button).collect();
        assert!(own
            .iter()
            .all(|quad| quad.border_widths == Edges::all(px(0.).scale(scale))));
        assert!(
            own.iter().any(|quad| {
                quad.background
                    .as_solid()
                    .is_some_and(|fill| fills.is_none_or(|fills| fill == fills[state]))
                    && quad.corner_radii.top_left
                        == px(control_radius(14., Radius::Standard)).scale(scale)
            }),
            "{id}: plate state {state}"
        );
    }
    cx.simulate_mouse_up(
        gpui::point(px(1.), px(1.)),
        MouseButton::Left,
        Modifiers::none(),
    );
}
