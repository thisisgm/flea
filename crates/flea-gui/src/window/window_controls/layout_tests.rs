//! gtk-decoration-layout values as GNOME, Ubuntu, KDE and elementary write them.
use super::*;

fn read(layout: Layout) -> [Vec<usize>; 2] {
    [layout.leading, layout.trailing].map(|side| side.into_iter().flatten().collect())
}

fn parsed(value: &str) -> Option<[Vec<usize>; 2]> {
    Layout::parse(value).map(read)
}

#[test]
fn each_desktops_layout_names_its_side_and_order() {
    let all = vec![MINIMIZE, MAXIMIZE, FULLSCREEN, CLOSE];
    for (value, leading, trailing) in [
        (":close", vec![], vec![CLOSE]),
        ("appmenu:close", vec![], vec![CLOSE]),
        (":minimize,maximize,close", vec![], all.clone()),
        ("icon:minimize,maximize,close", vec![], all.clone()),
        (
            "close,minimize,maximize:",
            vec![CLOSE, MINIMIZE, MAXIMIZE, FULLSCREEN],
            vec![],
        ),
        ("close:maximize", vec![CLOSE], vec![MAXIMIZE, FULLSCREEN]),
        (
            " close , minimize : maximize ",
            vec![CLOSE, MINIMIZE],
            vec![MAXIMIZE, FULLSCREEN],
        ),
        ("minimize,maximize,close", all.clone(), vec![]),
        (":close,close,minimize", vec![], vec![CLOSE, MINIMIZE]),
    ] {
        assert_eq!(parsed(value), Some([leading, trailing]), "{value}");
    }
}

#[test]
fn a_value_naming_no_button_falls_through_to_the_default() {
    for value in [
        "",
        ":",
        "menu:",
        "icon:spacer",
        "::",
        "garbage",
        "\u{0}",
        ",,,:,,,",
    ] {
        assert_eq!(parsed(value), None, "{value:?}");
        let text = format!("[Settings]\ngtk-decoration-layout={value}\n");
        assert_eq!(Layout::from_settings([text.as_str()]), Layout::default());
    }
    assert_eq!(
        read(Layout::default()),
        [vec![], vec![MINIMIZE, MAXIMIZE, FULLSCREEN, CLOSE]]
    );
}

#[test]
fn gtk4_answers_before_gtk3_and_a_silent_file_is_passed_over() {
    let named =
        |value| format!("[Settings]\ngtk-font-name=Sans 10\ngtk-decoration-layout={value}\n");
    let (left, right) = (named("close:"), named(":close"));
    let silent = "[Settings]\ngtk-theme-name=Adwaita\n";
    let read = |texts: &[&str]| read(Layout::from_settings(texts.iter().copied()));
    assert_eq!(read(&[&left, &right]), [vec![CLOSE], vec![]]);
    assert_eq!(read(&[silent, &right]), [vec![], vec![CLOSE]]);
    assert_eq!(
        read(&["[Other]\ngtk-decoration-layout=close:\n", &right]),
        [vec![], vec![CLOSE]]
    );
    let twice = format!("{left}gtk-decoration-layout=:close\n");
    assert_eq!(
        read(&[&twice]),
        [vec![], vec![CLOSE]],
        "GTK keeps the last value"
    );
}

#[test]
fn a_desktop_without_a_capability_loses_that_button_and_never_close() {
    let none = WindowControls {
        fullscreen: false,
        maximize: false,
        minimize: false,
        window_menu: false,
    };
    assert_eq!(
        read(Layout::default().supported(none)),
        [vec![], vec![CLOSE]]
    );
    let some = WindowControls {
        maximize: true,
        ..none
    };
    assert_eq!(
        read(Layout::default().supported(some)),
        [vec![], vec![MAXIMIZE, CLOSE]]
    );
}
