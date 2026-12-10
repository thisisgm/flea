use super::*;

// A session without Omarchy: the theme path Omarchy would own, and the folder GTK 4 apps read.
fn gtk_session(
    tag: &str,
) -> (
    crate::backend::testdir::TestDir,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    let root = crate::backend::testdir::TestDir::new(tag);
    let theme = root.join("home/.local/state/omarchy/current/theme/colors.toml");
    let gtk = root.dir("home/.config/gtk-4.0");
    root.assert_contains(&theme);
    (root, theme, gtk)
}
const GTK: &str =
    "@define-color window_bg_color #201f25;\n@define-color window_fg_color #e5e1e9;\n";
const GTK_PALETTE: &str = "background = '#201f25'\nforeground = '#e5e1e9'\nmuted = '#a3a0a8'\ndark_background = '#201f25'\n";
fn desktop_paths(gtk: &std::path::Path) -> DesktopPaths {
    DesktopPaths::at(
        gtk.parent().unwrap().into(),
        std::path::PathBuf::new(),
        false,
    )
}

#[test]
fn session_theme_uses_gtk_under_xdg_config_home() {
    use super::source::desktop_for;

    let thread = std::thread::current();
    let name = thread.name().unwrap();
    if std::env::var("FLEA_TUI_XDG_CONFIG_CHILD").as_deref() != Ok(name) {
        let root = crate::backend::testdir::TestDir::new("theme-gtk-path");
        let home = root.dir("home");
        root.dir("config/gtk-4.0");
        root.file("config/gtk-4.0/gtk.css", GTK);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env("FLEA_TUI_XDG_CONFIG_CHILD", name)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_STATE_HOME", root.join("state"))
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed;"),
            "{stdout}\n{stderr}"
        );
        return;
    }
    let theme = Theme::path();
    let desktop = desktop_for(&theme).unwrap();
    assert_eq!(desktop.config, std::env::var_os("XDG_CONFIG_HOME").unwrap());
    assert_eq!(read(&theme).as_deref(), Some(GTK_PALETTE));
    let other_theme = theme.with_file_name("other.toml");
    assert!(desktop_for(&other_theme).is_none());
    assert_eq!(read(&other_theme), None);
}

#[test]
fn gtk_background_without_foreground_does_not_supply_a_palette() {
    let (_root, theme, gtk) = gtk_session("theme-gtk-background-only");
    std::fs::write(
        gtk.join("gtk.css"),
        "@define-color window_bg_color #201f25;",
    )
    .unwrap();
    assert_eq!(
        read_at(&theme, Some(&desktop_paths(&gtk))).as_deref(),
        Some("")
    );
}

#[test]
fn without_omarchy_gtk_css_overrides_the_auxiliary_sheets() {
    let (_root, theme, gtk) = gtk_session("theme-gtk-load");
    assert!(read_at(&theme, Some(&desktop_paths(&gtk)))
        .unwrap()
        .is_empty());
    std::fs::write(
        gtk.join("colors.css"),
        "@define-color window_bg_color #112233; @define-color window_fg_color #eeeeee;",
    )
    .unwrap();
    std::fs::write(
        gtk.join("dank-colors.css"),
        "@define-color window_bg_color #101418; @define-color window_fg_color #eeeeee;",
    )
    .unwrap();
    let text = read_at(&theme, Some(&desktop_paths(&gtk))).unwrap();
    assert_eq!(Theme::from_text(&text).ground, "#101418");
    std::fs::write(gtk.join("gtk.css"), GTK).unwrap();
    let text = read_at(&theme, Some(&desktop_paths(&gtk))).unwrap();
    assert_eq!(text, GTK_PALETTE);
    assert_eq!(Theme::from_text(&text).ground, "#201f25");
    assert_eq!(
        read_at(&theme, None),
        None,
        "a path that is not the session theme read the GTK folder"
    );
}
#[test]
fn an_oversized_gtk_css_leaves_both_auxiliary_sheets_in_the_tui_palette() {
    let thread = std::thread::current();
    let name = thread.name().unwrap();
    if std::env::var("FLEA_TUI_OVERSIZED_GTK_CHILD").as_deref() != Ok(name) {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env("FLEA_TUI_OVERSIZED_GTK_CHILD", name)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed;"),
            "{stdout}\n{stderr}"
        );
        assert!(
            stderr.is_empty(),
            "the live reader wrote over the alternate screen: {stderr}"
        );
        return;
    }
    let (_root, theme, gtk) = gtk_session("theme-gtk-oversized");
    std::fs::write(
        gtk.join("colors.css"),
        "@define-color window_bg_color #201f25;",
    )
    .unwrap();
    std::fs::write(
        gtk.join("dank-colors.css"),
        "@define-color window_fg_color #e5e1e9;",
    )
    .unwrap();
    let oversized = format!(
        "@define-color window_bg_color #ffffff;{}",
        " ".repeat(THEME_BYTES)
    );
    std::fs::write(gtk.join("gtk.css"), oversized).unwrap();
    let palette = Theme::from_text(&read_at(&theme, Some(&desktop_paths(&gtk))).unwrap());
    assert_eq!(palette.ground, "#201f25");
    assert_eq!(palette.foreground, ansi("#e5e1e9", false));
}
#[test]
fn without_omarchy_a_rewritten_gtk_sheet_reaches_the_live_theme() {
    let (_root, theme, gtk) = gtk_session("theme-gtk-live");
    std::fs::write(gtk.join("dank-colors.css"), GTK).unwrap();
    let watch = Watch::start_at(theme, Some(desktop_paths(&gtk))).unwrap();
    assert_eq!(
        watch
            .updates
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap()
            .text,
        GTK_PALETTE
    );
    std::fs::write(
        gtk.join("dank-colors.css"),
        "@define-color window_bg_color #ffffff; @define-color window_fg_color #000000;",
    )
    .unwrap();
    let source = watch
        .updates
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    assert_eq!(
        Theme::from_source(&source, Depth::Truecolor).ground,
        "#ffffff"
    );
}

#[test]
fn light_desktop_theme_paints_its_ground_even_in_a_dark_terminal() {
    let (root, path, gtk) = gtk_session("theme-desktop-terminal-ground");
    std::fs::write(
        gtk.join("gtk.css"),
        "@define-color window_bg_color #f0f0f0; @define-color window_fg_color #171717;",
    )
    .unwrap();
    let watch = Watch::start_at(path.clone(), Some(desktop_paths(&gtk))).unwrap();
    let next = || {
        watch
            .updates
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap()
    };
    let desktop = next();
    let theme = Theme::from_source(&desktop, Depth::Truecolor);
    assert_eq!(
        theme.base(),
        "\x1b[0m\x1b[48;2;240;240;240m\x1b[38;2;23;23;23m"
    );
    assert_eq!(theme.dim.unwrap().background, theme.background);
    assert!(Theme::from_source(&desktop, Depth::Mono)
        .background
        .is_empty());

    root.dir("home/.local/state/omarchy/current/theme");
    std::fs::write(path, &desktop.text).unwrap();
    assert_eq!(
        Theme::from_source(&next(), Depth::Truecolor).background,
        GROUND
    );
    assert_eq!(Theme::from_text(&desktop.text).background, GROUND);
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
    std::fs::write(
        gtk.join("colors.css"),
        format!(
            "@define-color window_bg_color #000000; @define-color window_fg_color #ffffff;{}",
            " ".repeat(THEME_BYTES)
        ),
    )
    .unwrap();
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
