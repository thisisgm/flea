use super::*;
use crate::{
    g2::doc_preview::archive::capture_inks,
    palette::{hidden_name_ink, Theme},
    window::{glass, preview_facts::capture_name_ink},
};
use gpui::WindowBackgroundAppearance;

#[gpui::test]
fn glass_p1_columns_preview_and_archive_paint_lifted_names(cx: &mut TestAppContext) {
    let (shell, mut cx) = host::open(cx, "/files");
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
    super::super::test_shell::land(&shell, &mut cx, "/files", vec![row], 1);
    let lines = host::local(&shell, &mut cx, "/files");
    host::meta(
        &shell,
        &mut cx,
        &lines,
        r#","entries":2,"names":[{"n":".secret","d":false},{"n":"readme","d":false}]"#,
    );
    host::pump(&mut cx);

    let glass_muted = theme.glass.chrome_inks.expect("glass roles")[2];
    assert_ne!(theme.muted, glass_muted);
    assert_ne!(hidden_name_ink(glass_muted, theme.background), glass_ink);
    for (appearance, expected, ordinary) in [
        (
            WindowBackgroundAppearance::Transparent,
            glass_ink,
            glass_muted,
        ),
        (WindowBackgroundAppearance::Opaque, solid_ink, theme.muted),
    ] {
        let (entries, name) = cx.update(|window, cx| {
            glass::mount(window, appearance, cx);
            window.refresh();
            capture_name_ink(|| capture_inks(|| window.draw(cx)))
        });
        assert_eq!(
            (name, entries.as_slice()),
            (Some(expected), [expected, ordinary].as_slice())
        );
    }
}

#[gpui::test]
fn glass_p1_columns_document_paints_lifted_syntax(cx: &mut TestAppContext) {
    use crate::window::selection_preview::{docs::Doc, Mounted};
    use flea::{
        jsondoc::Json,
        theme::{Material, Theme as Core},
    };
    use WindowBackgroundAppearance::{Opaque, Transparent};

    let (shell, mut cx) = host::open(cx, "/files");
    let colors =
        "background='#2e3440'\ndark_background='#222730'\nforeground='#d8dee9'\nmagenta='#506175'";
    let theme = Theme {
        glass: glass::Inputs::resolve(colors, "", "", false, true),
        ..Theme::from_text(colors)
    };
    let material = Material::from_colors(
        &Core::resolve(colors, "", "", None, "monospace").colors,
        true,
    );
    let syntax = theme.code_inks[4];
    let raw = crate::ipc::rows::colour(syntax);
    let lifted = material
        .lift_over_washes(
            crate::palette::color(syntax),
            theme.glass.wanted_alpha,
            glass::TEXT_CONTRAST,
            &[],
        )
        .hex();
    assert_ne!(lifted, raw);
    cx.update(|window, cx| {
        cx.set_global(theme);
        glass::mount(window, Transparent, cx);
    });

    let row = host::file("main.rs", "text-x-rust", "Rust source code", 0o100644);
    super::super::test_shell::land(&shell, &mut cx, "/files", vec![row], 1);
    let lines = host::local(&shell, &mut cx, "/files");
    let code = host::ask(&lines, "code");
    host::meta(&shell, &mut cx, &lines, r#","lines":1"#);
    host::answer(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"code","token":{},"slot":"column","state":"styled","first":{},"total":1,"lines":[[5,"fn"]]}}"#,
            host::field(code, "token"),
            host::field(code, "first")
        ),
    );
    host::pump(&mut cx);

    for (appearance, expected) in [
        (Transparent, &lifted),
        (Opaque, &raw),
        (Transparent, &lifted),
    ] {
        cx.update(|window, cx| {
            glass::mount(window, appearance, cx);
            window.refresh();
            window.draw(cx);
        });
        let capture = shell.read_with(&cx, |shell, cx| {
            let preview = shell
                .selection_preview(0)
                .expect("selection preview")
                .read(cx);
            match &preview
                .drawn
                .as_ref()
                .expect("document frame drawn")
                .mounted
            {
                Mounted::Doc(Doc::Code(code)) => code.read(cx).language_capture(),
                _ => panic!("the preview paints code"),
            }
        });
        assert_eq!(
            capture.get("bodies"),
            Some(&Json::Arr(vec![Json::Str("fn".into())]))
        );
        assert_eq!(
            capture.get("colors"),
            Some(&Json::Arr(vec![Json::Str(expected.clone())])),
            "{appearance:?}"
        );
    }
}
