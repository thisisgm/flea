use super::*;
use crate::{
    g2::doc_preview::archive::capture_inks,
    palette::{hidden_name_ink, Theme},
    window::{glass, preview_facts::capture_name_ink},
};
use gpui::WindowBackgroundAppearance;

#[gpui::test]
fn columns_preview_and_archive_paint_hidden_names_on_glass(cx: &mut TestAppContext) {
    let (shell, cx) = host::open(cx, "/files");
    let colors = r##"
mode = "light"
muted = "#acb0be"
background = "#eff1f5"
foreground = "#4c4f69"
"##;
    let theme = Theme {
        glass: glass::Inputs::resolve(colors, "", "", false, true),
        ..Theme::from_text(colors)
    };
    let glass_ink = theme.glass.chrome_inks.unwrap()[glass::HIDDEN_NAME_SLOT];
    let solid_ink = hidden_name_ink(theme.muted, theme.background);
    assert_ne!(glass_ink, solid_ink);
    cx.update(|window, cx| {
        cx.set_global(theme);
        glass::mount(window, WindowBackgroundAppearance::Transparent, cx);
    });

    let mut row = host::file("pack.zip", "package-x-generic", "Archive", 0o100644);
    row.rule_hidden = true;
    super::super::test_shell::land(&shell, cx, "/files", vec![row], 1);
    let lines = host::local(&shell, cx, "/files");
    host::meta(
        &shell,
        cx,
        &lines,
        r#","entries":2,"names":[{"n":".secret","d":false},{"n":"readme","d":false}]"#,
    );
    host::pump(cx);

    for (appearance, expected) in [
        (WindowBackgroundAppearance::Transparent, glass_ink),
        (WindowBackgroundAppearance::Opaque, solid_ink),
    ] {
        let (entries, name) = cx.update(|window, cx| {
            glass::mount(window, appearance, cx);
            window.refresh();
            capture_name_ink(|| capture_inks(|| window.draw(cx).clear(cx)))
        });
        assert_eq!(
            (name, entries.as_slice()),
            (Some(expected), [expected, theme.muted].as_slice())
        );
    }
}
