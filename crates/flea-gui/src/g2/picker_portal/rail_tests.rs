//! #205: the live chooser mounts picker-open's places rail, one flat list with no headings, and its rows open their places.
use super::process::Line;
use super::rail::{entries, WIDTH};
use super::tests::fixture::{fixture, Fixture};
use flea::jsondoc;
use flea::ui_logic_rail_places::{
    order::{Heading, RailSection},
    rail::{Group, Kind, RailEntry},
};
use gpui::{Modifiers, TestAppContext};

fn drive(label: &str, kind: Kind, mounted: bool) -> RailEntry {
    RailEntry {
        group: Group::Device,
        kind,
        label: label.into(),
        path: format!("/run/media/{label}"),
        device: format!("/dev/{label}"),
        mounted: Some(mounted),
        glyph: "drive",
        ..RailEntry::default()
    }
}

#[test]
fn the_rail_is_recent_then_favourites_then_home_then_drives_and_phones() {
    let favourites = jsondoc::parse(
        r#"[{"label":"Work","path":"~/Work"},{"label":"NAS","path":"smb://nas/share"},{"label":"Notes","path":"file:///srv/notes"}]"#,
    )
    .unwrap();
    let devices = [RailSection {
        heading: Heading::Key("settings.places.devices"),
        rows: vec![
            drive("usb", Kind::Volume, true),
            drive("phone", Kind::Phone, true),
        ],
    }];
    let rows = entries(true, favourites.as_array().unwrap(), "/h", "", &devices);
    let paths: Vec<&str> = rows.iter().map(|row| row.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "flea:recent",
            "/h/Work",
            "smb://nas/share",
            "file:///srv/notes",
            "/h",
            "/run/media/usb",
            "/run/media/phone"
        ],
        "one list in PickerPlaces.qml's order, including remote favourites and phones"
    );
    let saving = entries(false, &[], "/h", "", &[]);
    assert_eq!(
        saving.iter().map(|row| row.kind).collect::<Vec<_>>(),
        [Kind::Home],
        "a save has no Recent to write into"
    );
}

fn listed(f: &mut Fixture, path: &str) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":1,"path":"{path}"}}"#
    )));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a.txt","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"}]}"#.into()));
    f.cx.run_until_parked();
}

#[gpui::test]
fn the_open_chooser_draws_one_flat_rail_beside_the_listing(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    listed(&mut f, "/d");
    assert_eq!(
        f.read(|picker| picker
            .rail
            .labels
            .iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()),
        ["Recent", "Home"],
        "picker-open's rows: Recent, then Home"
    );
    let rail =
        f.cx.debug_bounds("picker-rail")
            .expect("the rail is mounted");
    let body =
        f.cx.debug_bounds("picker-grid-view")
            .expect("the path strip is drawn");
    assert_eq!(
        f32::from(rail.size.width),
        WIDTH + 1.,
        "Theme.space(172) and its rule"
    );
    assert!(
        rail.top() > body.bottom() - gpui::px(1.),
        "the rail stands under the path strip"
    );
    let first = f.cx.debug_bounds("picker-rail-row-0").unwrap();
    let second = f.cx.debug_bounds("picker-rail-row-1").unwrap();
    assert_eq!(
        f32::from(first.top() - rail.top()),
        7.,
        "rows start 7 px under the strip"
    );
    assert_eq!(f32::from(first.size.height), 29.);
    assert_eq!(
        second.top(),
        first.bottom(),
        "no heading or gap between the rows: one flat list"
    );
    assert_eq!(first.left(), rail.left());
}

#[gpui::test]
fn a_save_chooser_offers_no_recent(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"mode":"save","name":"a.txt","folder":"/d"}"#, None);
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker
            .rail
            .labels
            .iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()),
        ["Home"]
    );
}

#[gpui::test]
fn a_press_on_home_lists_home_and_leaves_the_keyboard_on_the_files(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    listed(&mut f, "/d");
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    let home = f.cx.debug_bounds("picker-rail-row-1").unwrap().center();
    f.cx.simulate_click(home, Modifiers::none());
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        "/home/test"
    );
    assert!(
        f.listing
            .sent()
            .last()
            .unwrap()
            .contains(r#""path":"/home/test""#),
        "the listing child is asked for Home"
    );
    let picker = f.picker.clone();
    assert!(
        f.cx.update(|window, cx| {
            let picker = picker.read(cx);
            picker.focus.is_focused(window) && !picker.rail.focus.is_focused(window)
        }),
        "a press leaves the keyboard on the files, as picker-recent-list draws"
    );
}

#[gpui::test]
fn recent_lists_the_history_paths_under_the_base_and_opens_a_folder_row(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    listed(&mut f, "/d");
    let history = f.root.0.join("recently-used.xbel");
    std::fs::write(
        &history,
        r#"<?xml version="1.0"?><xbel version="1.0"><bookmark href="file:///srv/a.png" added="2026-10-01T10:00:00Z" modified="2026-10-01T10:00:00Z" visited="2026-10-01T10:00:00Z"/><bookmark href="file:///srv/docs" added="2026-10-02T10:00:00Z" modified="2026-10-02T10:00:00Z" visited="2026-10-02T10:00:00Z"/></xbel>"#,
    )
    .unwrap();
    f.update(|picker, cx| {
        picker.rail.history = history.to_string_lossy().into_owned();
        picker.rail_choose(0, cx);
    });
    f.settle(|f| {
        f.listing
            .sent()
            .last()
            .is_some_and(|line| line.contains("listpaths"))
    });
    let line = f.listing.sent().last().cloned().unwrap();
    assert!(
        line.starts_with(r#"{"c":"listpaths","paths":["#)
            && line.contains(r#""/srv/a.png""#)
            && line.contains(r#""/srv/docs""#),
        "{line}"
    );
    f.listing
        .say(Line::Reply(r#"{"t":"listed","n":1,"path":"/"}"#.into()));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"srv/docs","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]}"#.into()));
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| (picker.listing.state, picker.listing.names.clone())),
        ("ready", vec!["srv/docs".to_owned()]),
        "the listing under the base \"/\" is Recent's own answer"
    );
    f.update(|picker, cx| picker.activate_row(0, cx));
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        "/srv/docs",
        "a Recent folder row opens its own path"
    );
}

#[gpui::test]
fn picker_drive_squares_share_the_sidebar_inks_and_solid_fill(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    listed(&mut f, "/d");
    f.update(|picker, cx| {
        picker.rail.entries = vec![
            drive("mounted", Kind::Volume, true),
            drive("unmounted", Kind::Volume, false),
        ];
        picker.rail.labels = vec!["mounted".into(), "unmounted".into()];
        cx.notify();
    });
    f.cx.run_until_parked();
    let dots = [
        f.cx.debug_bounds("picker-rail-dot-0").unwrap(),
        f.cx.debug_bounds("picker-rail-dot-1").unwrap(),
    ];
    let (quads, scale, inks) = f.cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        (
            window.painted_quads(),
            window.scale_factor(),
            crate::palette::mount_inks(&theme),
        )
    });
    for (dot, ink) in dots.into_iter().zip(inks) {
        let square = quads
            .iter()
            .find(|quad| {
                (quad.bounds.origin.x.0 - f32::from(dot.origin.x) * scale).abs() < 0.5
                    && (quad.bounds.origin.y.0 - f32::from(dot.origin.y) * scale).abs() < 0.5
                    && (quad.bounds.size.width.0 - f32::from(dot.size.width) * scale).abs() < 0.5
            })
            .expect("a painted mount square");
        assert_eq!(square.background.as_solid(), Some(ink));
        assert_eq!(square.border_widths.top.0, 0.);
    }
}

#[gpui::test]
fn picker_drive_squares_clear_three_to_one_on_the_keyboard_row(cx: &mut TestAppContext) {
    use crate::palette::{color, Theme};

    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    listed(&mut f, "/d");
    f.update(|picker, cx| {
        picker.rail.entries = vec![
            drive("mounted", Kind::Volume, true),
            drive("unmounted", Kind::Volume, false),
        ];
        picker.rail.labels = vec!["mounted".into(), "unmounted".into()];
        cx.notify();
    });
    let focus = f.read(|picker| picker.rail.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    for index in 0..2 {
        f.update(|picker, cx| {
            picker.rail.cursor = index;
            cx.notify();
        });
        f.cx.run_until_parked();
        let [row, dot] = ["row", "dot"].map(|part| {
            let id: &'static str = format!("picker-rail-{part}-{index}").leak();
            f.cx.debug_bounds(id).unwrap()
        });
        let (quads, scale, theme) = f.cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
            (window.painted_quads(), window.scale_factor(), theme)
        });
        let painted = |bounds: gpui::Bounds<gpui::Pixels>| {
            quads
                .iter()
                .filter(|quad| {
                    (quad.bounds.origin.y.0 - f32::from(bounds.origin.y) * scale).abs() < 0.5
                        && (quad.bounds.size.width.0 - f32::from(bounds.size.width) * scale).abs()
                            < 0.5
                })
                .find_map(|quad| quad.background.as_solid())
                .expect("a painted fill")
        };
        let wash = painted(row);
        assert_eq!(wash, theme.accent.opacity(crate::controls::CURSOR));
        let ground = color(wash).over(color(theme.background)).quantized();
        let contrast = flea::theme::ratio(color(painted(dot)), ground);
        assert!(contrast >= 3., "row {index}: {contrast}");
    }
}

#[gpui::test]
fn picker_drive_squares_keep_the_sidebar_size_on_every_desktop_base(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    listed(&mut f, "/d");
    f.update(|picker, cx| {
        picker.rail.entries = vec![drive("usb", Kind::Volume, true)];
        picker.rail.labels = vec!["usb".into()];
        cx.notify();
    });
    // The desktop base is 12 without Omarchy, so the chooser's own lengths grow by 14/12 and 20/12.
    for (mode, side) in [(12, 5.), (14, 6.), (20, 9.)] {
        f.cx.update(|window, cx| {
            let fonts = crate::presentation::Fonts::from_sources("", "", "DejaVu Sans Mono".into());
            assert_eq!(fonts.base, 12);
            let settings = jsondoc::parse(&format!(
                r#"{{"display":{{"textSize":{{"mode":{mode}}}}}}}"#
            ))
            .unwrap();
            let face = fonts.typeface(&settings);
            assert_eq!(crate::g2::rail_places::rows::mount_side(&face), side);
            cx.set_global(face);
            cx.set_global(fonts);
            window.refresh();
        });
        f.cx.run_until_parked();
        f.cx.update(|window, cx| window.draw(cx).clear(cx));
        let square = f.cx.debug_bounds("picker-rail-dot-0").unwrap();
        assert_eq!(
            square.size,
            gpui::size(gpui::px(side), gpui::px(side)),
            "body {mode}"
        );
    }
}
