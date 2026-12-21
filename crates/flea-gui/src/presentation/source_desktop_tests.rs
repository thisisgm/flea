use super::*;
use crate::presentation::{fixture::Fixture, Service};
use std::time::Duration;

#[test]
fn omarchy_excludes_desktop_stats_reads_watches_and_portal_start() {
    let fixture = Fixture::new("omarchy-desktop-gate");
    let home = fixture.path().join("home");
    let config = fixture.path().join("config");
    let state = fixture.path().join("state");
    let sources = Sources::from_dirs(home, config.clone(), state);
    fixture.mkdir(sources.omarchy.as_ref().unwrap());
    for path in &sources.inputs[GTK_CSS..] {
        fixture.mkdir(path);
    }
    let palette = "background='#1a1b26'\nforeground='#a9b1d6'";
    fixture.write(&sources.inputs[OMARCHY_COLOURS], palette);
    assert!(sources.portal_path().is_none());
    assert!(sources.stamps().files[GTK_CSS..]
        .iter()
        .all(Option::is_none));
    let optional = sources.read_optional(|_, _, _| unreachable!());
    assert_eq!(optional.inputs, OptionalInputs::default());
    assert!(sources.read_for_launch().1.is_empty());
    assert!(sources
        .dirs(&[])
        .iter()
        .all(|watch| !watch.dir.starts_with(&config)
            || watch.dir.starts_with(config.join("fontconfig"))));
    let (service, initial) = Service::start_with(sources, Duration::from_millis(500), || {});
    assert!(initial.theme == Theme::from_text(palette));
    drop(service);
    fixture.cleanup();
}

#[test]
fn kde_atomic_save_and_user_override_deletion_publish_each_authoritative_palette() {
    let fixture = Fixture::new("native-desktop-watch");
    let home = fixture.path().join("home");
    let config = fixture.path().join("config");
    let state = fixture.path().join("state");
    let mut sources = Sources::from_dirs(home, config, state);
    sources.kde_first = true;
    sources.portal_cache = None;
    let omarchy = sources.omarchy.clone().unwrap();
    let kde = sources.inputs[KDE_GLOBALS].clone();
    let user = sources.inputs[USER_COLORS].clone();
    let palette = |ground| Theme::from_text(&format!("background='{ground}'")).background;
    fixture.write(
        &kde,
        "[Colors:View]\nBackgroundNormal=255,255,255\nForegroundNormal=0,0,0\n",
    );
    fixture.write(
        &sources.inputs[GTK_CSS],
        "@define-color window_bg_color #112233; @define-color window_fg_color #ffffff;",
    );
    fixture.mkdir(user.parent().unwrap());
    let (service, initial) = Service::start_with(sources, Duration::from_secs(3600), || {});
    assert_eq!(initial.theme.background, palette("#ffffff"));
    let updates = service.subscribe();
    updates.try_recv().unwrap();
    let next = |ground| {
        let snapshot = futures_lite::future::block_on(futures_lite::future::or(
            async { updates.recv().await.unwrap() },
            async {
                async_io::Timer::after(Duration::from_secs(3)).await;
                panic!("no publication for {ground}");
            },
        ));
        assert_eq!(snapshot.theme.background, palette(ground));
    };
    let save = kde.with_extension("tmp");
    fixture.write(
        &save,
        "[Colors:View]\nBackgroundNormal=202,212,222\nForegroundNormal=0,0,0\n",
    );
    std::fs::rename(save, &kde).unwrap();
    next("#cad4de");

    let save = user.with_extension("tmp");
    fixture.write(&save, "background='#abcdef'");
    std::fs::rename(save, &user).unwrap();
    next("#abcdef");
    fixture.check(&user).unwrap();
    std::fs::remove_file(user).unwrap();
    next("#cad4de");

    let prepared = omarchy.with_extension("prepared");
    fixture.write(
        &prepared.join("current/theme/colors.toml"),
        "background='#123456'",
    );
    std::fs::rename(&prepared, &omarchy).unwrap();
    next("#123456");
    std::fs::rename(&omarchy, prepared).unwrap();
    next("#cad4de");
    drop(service);
    fixture.cleanup();
}

#[test]
fn glass_p1_uses_the_custom_desktop_colors() {
    let fixture = Fixture::new("glass-p1-desktop");
    let sources = Sources::from_dirs(
        fixture.path().join("home"),
        fixture.path().join("config"),
        fixture.path().join("state"),
    );
    let mut input: Inputs = Default::default();
    input.set(USER_COLORS, Some(
        "background='#eff1f5'\ndark_background='#e3e4e8'\nforeground='#4c4f69'\naccent='#1e66f5'"
            .into(),
    ));
    input.set(GLASSY, Some(String::new()));
    let user = desktop_theme::resolve(None, false, &sources.desktop(&input), None);
    let (snapshot, _) = sources.resolve(&input, "monospace");
    assert_eq!(
        snapshot.theme.background,
        Theme::from_text(&user.text).background
    );
    let expected = crate::window::glass::Inputs::resolve(&user.text, "", "", false, true);
    let fallback = crate::window::glass::Inputs::resolve("", "", "", false, true);
    assert_ne!(expected.chrome_inks, fallback.chrome_inks);
    assert_eq!(snapshot.theme.glass, expected);
    fixture.cleanup();
}
