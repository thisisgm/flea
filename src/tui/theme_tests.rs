use super::*;

const BENCH: &str = "background='#1c120d'\ndark_background='#150d0a'\nforeground='#c6b395'\naccent='#d28a41'\nmuted='#68544b'\nred='#d65a4f'";
#[test]
fn t3_palette_precedence_and_board_wash_alphas_are_preserved() {
    let theme = Theme::from_text(BENCH);
    for depth in [Depth::Truecolor, Depth::Indexed, Depth::Sixteen] { assert_eq!(Theme::with_depth(BENCH, depth).background, GROUND); }
    assert_eq!(theme.cursor, ansi(&blend("#d28a41", "#1c120d", 0.18), true));
    assert_eq!(theme.selected, ansi(&blend("#c6b395", "#1c120d", 0.18), true));
    assert_eq!(theme.tab, ansi(&blend("#c6b395", "#1c120d", 0.08), true));
    assert_eq!(theme.border, ansi(&blend("#c6b395", "#1c120d", 0.12), false));
    assert_ne!(theme.selected, theme.marked);
    let p = Theme::from_text("color7='#112233'\ncolor0='#010203'\ncolor4='#445566'\naccent='#123456'\nred='#654321'\ncolor1='#abcdef'");
    assert_eq!(p.foreground, ansi("#112233", false));
    assert_eq!(p.background, GROUND);
    assert_eq!(p.selected, ansi(&blend("#112233", "#010203", 0.18), true));
    assert_eq!(p.accent, ansi(&ensure("#123456", "#010203", 3.0), false));
    assert_eq!(p.error, ansi(&contrast("#abcdef", "#010203"), false));
    assert_eq!(Theme::from_text("foreground='oops'").foreground, ansi("#cacccc", false));
    assert_eq!(contrast("#ffffff", "#000000"), "#ffffff");
    assert_eq!(contrast("#707880", "#101315"), "#767e85");
}
#[test]
fn t3_color_fallbacks_emit_only_their_supported_sgr_forms() {
    let low = Theme::with_depth(BENCH, Depth::Sixteen);
    let indexed = Theme::with_depth(BENCH, Depth::Indexed);
    assert!(!low.base().contains(";2;") && !low.base().contains(";5;"));
    assert!(indexed.base().contains(";5;") && !indexed.base().contains(";2;"));
    let row = crate::tui::render::frame_tests::entry("notes.txt", false, 99);
    let output = crate::tui::cells::row(&row, 51, None, false, crate::tui::cells::RowStyle { cursor: true, focused: true, ..Default::default() }, &low, "");
    assert!(output.contains("\x1b[7m"));
    assert!(!crate::tui::render::frame_tests::plain(&output).contains('▎'));
}
#[test]
fn t3_selection_plate_keeps_text_contrast_and_grey_error_roles_fall_back() {
    for (foreground, background, accent) in [("#c6b395", "#1c120d", "#d28a41"), ("#575279", "#faf4ed", "#d7827e"),
        ("#e0def4", "#191724", "#c4a7e7"), ("#ffffff", "#000000", "#ffffff")] {
        let mut alpha = 0.35;
        while alpha > 0.12 && ratio(rgb(foreground), rgb(&blend(foreground, background, alpha))) < 4.5 { alpha -= 0.01; }
        assert!(ratio(rgb(foreground), rgb(&blend(foreground, background, alpha))) >= 4.5);
        assert!(ratio(rgb(foreground), rgb(&blend(accent, background, 0.18))) >= 4.5);
    }
    assert_eq!(Theme::from_text("red='#888888'").error, Theme::from_text("").foreground);
}
#[test]
fn t3_live_theme_reads_only_bounded_regular_files_and_follows_changes() {
    let root = crate::backend::testdir::TestDir::new("tui-t3-theme");
    let path = root.file("colors.toml", BENCH);
    let watch = Watch::start(path.clone());
    assert_eq!(watch.updates.recv_timeout(std::time::Duration::from_secs(2)).unwrap(), BENCH);
    let saved = root.file("colors.next", "background='#ffffff'");
    root.assert_contains(&path);
    std::fs::rename(saved, &path).unwrap();
    assert_eq!(watch.updates.recv_timeout(std::time::Duration::from_secs(2)).unwrap(), "background='#ffffff'");
    assert!(read(root.path()).is_none());
    std::fs::write(&path, "x".repeat(65537)).unwrap();
    assert!(read(&path).is_none());
}
#[test]
fn in_place_rewrite_keeps_previous_palette() {
    let root = crate::backend::testdir::TestDir::new("theme-rewrite");
    let path = root.file("colors.toml", BENCH);
    root.assert_contains(&path);
    let watch = Watch::start(path.clone());
    assert_eq!(watch.updates.recv_timeout(std::time::Duration::from_secs(3)).unwrap(), BENCH);
    let _writer = std::fs::OpenOptions::new().write(true).truncate(true).open(&path).unwrap();
    let transient = watch.updates.recv_timeout(std::time::Duration::from_millis(750)).ok();
    std::fs::write(&path, "background='#ffff").unwrap();
    let partial = watch.updates.recv_timeout(std::time::Duration::from_millis(750)).ok();
    std::fs::write(&path, "background='#ffffff'").unwrap();
    let complete = watch.updates.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
    println!("transient {transient:?}; partial {partial:?}; complete {complete:?}");
    assert_eq!(complete, "background='#ffffff'");
    assert_eq!((transient, partial), (None, None), "a rewrite caught empty or cut short replaced the live palette");
}
#[test]
fn a_read_that_changes_before_its_second_look_is_not_published() {
    let root = crate::backend::testdir::TestDir::new("theme-settle");
    let path = root.file("colors.toml", "background='#ffffff'\nforeground='#00");
    root.assert_contains(&path);
    let full = "background='#ffffff'\nforeground='#000000'\n";
    assert_eq!(settled(&path, None, || root.replace_file(&path, full)), None, "a read cut after its first colour was published");
    assert_eq!(settled(&path, None, || {}).as_deref(), Some(full));
    assert_eq!(settled(&path, Some(full), || panic!("an unchanged read waits for a second look")), None);
}
// A session without Omarchy: the theme path Omarchy would own, and the folder GTK 4 apps read.
fn gtk_session(tag: &str) -> (crate::backend::testdir::TestDir, std::path::PathBuf, std::path::PathBuf) {
    let root = crate::backend::testdir::TestDir::new(tag);
    let theme = root.join("home/.local/state/omarchy/current/theme/colors.toml");
    let gtk = root.dir("home/.config/gtk-4.0");
    root.assert_contains(&theme);
    (root, theme, gtk)
}
const GTK: &str = "@define-color window_bg_color #201f25;\n@define-color window_fg_color #e5e1e9;\n";
const GTK_PALETTE: &str = "background = '#201f25'\nforeground = '#e5e1e9'\nmuted = '#a3a0a8'\ndark_background = '#201f25'\n";
fn desktop_paths(gtk: &std::path::Path) -> DesktopPaths {
    DesktopPaths::at(
        gtk.parent().unwrap().into(),
        std::path::PathBuf::new(),
        false,
    )
}

#[test]
fn without_omarchy_gtk_css_overrides_the_auxiliary_sheets() {
    let (_root, theme, gtk) = gtk_session("theme-gtk-load");
    assert!(read_at(&theme, Some(&desktop_paths(&gtk)))
        .unwrap()
        .is_empty());
    std::fs::write(gtk.join("colors.css"), "@define-color window_bg_color #112233;").unwrap();
    std::fs::write(gtk.join("dank-colors.css"), "@define-color window_bg_color #101418;").unwrap();
    assert!(read_at(&theme, Some(&desktop_paths(&gtk)))
        .unwrap()
        .is_empty());
    std::fs::write(gtk.join("gtk.css"), GTK).unwrap();
    let text = read_at(&theme, Some(&desktop_paths(&gtk))).unwrap();
    assert_eq!(text, GTK_PALETTE);
    assert_eq!(Theme::from_text(&text).ground, "#201f25");
    assert_eq!(read_at(&theme, None), None, "a path that is not the session theme read the GTK folder");
}
#[test]
fn an_oversized_gtk_css_leaves_both_auxiliary_sheets_in_the_tui_palette() {
    let thread = std::thread::current();
    let name = thread.name().unwrap();
    if std::env::var("FLEA_TUI_OVERSIZED_GTK_CHILD").as_deref() != Ok(name) {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env("FLEA_TUI_OVERSIZED_GTK_CHILD", name)
            .output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success() && stdout.contains("1 passed;"), "{stdout}\n{stderr}");
        assert!(stderr.is_empty(), "the live reader wrote over the alternate screen: {stderr}");
        return;
    }
    let (_root, theme, gtk) = gtk_session("theme-gtk-oversized");
    std::fs::write(gtk.join("colors.css"), "@define-color window_bg_color #201f25;").unwrap();
    std::fs::write(gtk.join("dank-colors.css"), "@define-color window_fg_color #e5e1e9;").unwrap();
    let oversized = format!("@define-color window_bg_color #ffffff;{}", " ".repeat(THEME_BYTES));
    std::fs::write(gtk.join("gtk.css"), oversized).unwrap();
    let palette = Theme::from_text(&read_at(&theme, Some(&desktop_paths(&gtk))).unwrap());
    assert_eq!(palette.ground, "#201f25");
    assert_eq!(palette.foreground, ansi("#e5e1e9", false));
}
#[test]
fn without_omarchy_a_rewritten_gtk_sheet_reaches_the_live_theme() {
    let (_root, theme, gtk) = gtk_session("theme-gtk-live");
    std::fs::write(gtk.join("dank-colors.css"), GTK).unwrap();
    let watch = Watch::start_at(theme, Some(desktop_paths(&gtk)));
    assert_eq!(
        watch
            .updates
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap(),
        GTK_PALETTE
    );
    std::fs::write(gtk.join("dank-colors.css"), "@define-color window_bg_color #ffffff;").unwrap();
    assert_eq!(
        watch
            .updates
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap(),
        ""
    );
}
#[test]
fn on_omarchy_the_gtk_sheets_are_never_read() {
    let (root, theme, gtk) = gtk_session("theme-gtk-omarchy");
    std::fs::write(gtk.join("gtk.css"), GTK).unwrap();
    root.dir("home/.local/state/omarchy");
    let desktop = desktop_paths(&gtk);
    assert_eq!(
        read_at(&theme, Some(&desktop)),
        None,
        "a theme swap's gap painted GTK colours"
    );
    let no_settle = || panic!("nothing to settle");
    assert_eq!(settled_at(&theme, Some(&desktop), None, no_settle), None);
    root.dir("home/.local/state/omarchy/current/theme");
    std::fs::write(&theme, BENCH).unwrap();
    assert_eq!(read_at(&theme, Some(&desktop)).as_deref(), Some(BENCH));
}
#[test]
fn an_unreadable_gtk_sheet_is_skipped_and_the_others_still_paint() {
    let (root, theme, gtk) = gtk_session("theme-gtk-unreadable");
    std::fs::write(gtk.join("colors.css"), format!("@define-color window_bg_color #000000;{}", " ".repeat(THEME_BYTES))).unwrap();
    root.dir("home/.config/gtk-4.0/gtk.css");
    assert!(read_at(&theme, Some(&desktop_paths(&gtk)))
        .unwrap()
        .is_empty());
    std::fs::write(gtk.join("dank-colors.css"), GTK).unwrap();
    assert_eq!(
        read_at(&theme, Some(&desktop_paths(&gtk))).as_deref(),
        Some(GTK_PALETTE)
    );
}
// The prompt field is the foreground's 7% over the background; its stem wash eases from 24% only as far as foreground text needs.
#[test]
fn prompt_field_and_stem_wash_keep_text_contrast() {
    let theme = Theme::from_text(BENCH);
    let field = blend("#c6b395", "#1c120d", 0.07);
    assert_eq!(theme.field, ansi(&field, true));
    assert_eq!(theme.stem, ansi(&blend("#d28a41", &field, 0.24), true), "full strength where the text already reads");
    assert_eq!(theme.ext, ansi(&ensure(&contrast(&contrast("#68544b", "#1c120d"), "#150d0a"), &field, 4.5), false));
    let bright = Theme::from_text("background='#000000'\nforeground='#b0b0b0'\naccent='#ffffff'");
    let field = blend("#b0b0b0", "#000000", 0.07);
    assert!(ratio(rgb("#b0b0b0"), rgb(&blend("#ffffff", &field, 0.23))) < 4.5, "the fixture needs the easing");
    assert_eq!(bright.stem, ansi(&blend("#ffffff", &field, 0.22), true));
}
// The card frame eases to 3:1 under the menu wash, its rule is the track at 40%, and syntax inks lift to the ground's contrast.
#[test]
fn card_inks_take_the_board_track_frame_rule_and_syntax_values() {
    let theme = Theme::from_text(BENCH);
    let frame = ensure("#68544b", "#1c120d", 3.0);
    let outline = ensure(&frame, &blend("#c6b395", "#1c120d", 0.08), 3.0);
    // The board's #715e56 and #7a6860, within the one-step rounding between its script and this one.
    for (ink, board) in [(&frame, "#715e56"), (&outline, "#7a6860")] {
        assert!(rgb(ink).iter().zip(rgb(board)).all(|(a, b)| (a - b).abs() <= 1.0 / 255.0 + 1e-9), "{ink} against the board's {board}");
    }
    assert_eq!(theme.track, ansi(&frame, false));
    assert_eq!(theme.frame, ansi(&outline, false));
    assert_eq!(theme.rule, ansi(&blend(&frame, "#1c120d", 0.4), false));
    assert_eq!(theme.syntax[0], ansi(&contrast("#d65a4f", "#1c120d"), false));
    assert_eq!(theme.syntax[1], ansi(&contrast("#c6b395", "#1c120d"), false), "a missing palette ink falls back to the foreground");
    assert_eq!(theme.ground, "#1c120d");
}
#[test]
fn the_scrim_mixes_every_ink_halfway_to_the_ground() {
    let theme = Theme::from_text(BENCH);
    let scrim = theme.dim.as_deref().unwrap();
    assert_eq!(scrim.foreground, ansi(&blend("#c6b395", "#1c120d", 0.5), false));
    let outline = ensure(&ensure("#68544b", "#1c120d", 3.0), &blend("#c6b395", "#1c120d", 0.08), 3.0);
    assert_eq!(scrim.frame, ansi(&blend(&outline, "#1c120d", 0.5), false));
    assert_eq!(scrim.background, theme.background);
    assert!(scrim.dim.is_none());
    assert_eq!(Theme::with_depth(BENCH, Depth::Indexed).dim.unwrap().depth, Depth::Indexed);
}
