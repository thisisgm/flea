use super::{receive, start, DirWatch, Signal};
use crate::presentation::{fixture::Fixture, source::Sources};
use std::time::{Duration, Instant};

// A tick no test run reaches, so only an inotify event can send the wake.
const UNREACHED_TICK: Duration = Duration::from_secs(3600);
// Turns a dead inotify path into a failure instead of a hang.
const GUARD: Duration = Duration::from_secs(10);

// Omarchy swaps the theme folder by renaming it into place; that rename alone must wake the worker (THEME-GLASS, native2 GPUI 475 ms, v0.3.12 27 ms).
#[test]
fn theme_glass_a_theme_folder_rename_wakes_the_worker_without_a_tick() {
    let fixture = Fixture::new("wake");
    let dir = fixture.path().to_path_buf();
    let current = dir.join("current");
    let theme = current.join("theme");
    let inputs = [
        theme.join("colors.toml"),
        theme.join("shell.toml"),
        dir.join("config/shell.toml"),
        dir.join("fontconfig/fonts.conf"),
        dir.join("fontconfig/conf.d/im.conf"),
        dir.join("toggles/window-opaque.lua"),
        dir.join("toggles/window-glassy.lua"),
        dir.join("gtk-4.0/gtk.css"),
        dir.join("gtk-4.0/colors.css"),
        dir.join("gtk-4.0/dank-colors.css"),
        dir.join("gtk-4.0/settings.ini"),
    ];
    fixture.mkdir(&current.join("next"));
    let (wake, woken) = async_channel::unbounded();
    let _waker = start(
        Sources::at(inputs, dir.join("fc-match")).dirs(),
        UNREACHED_TICK,
        wake,
    )
    .unwrap();
    std::fs::rename(current.join("next"), &theme).unwrap();
    assert!(
        matches!(
            receive(&woken, Instant::now() + GUARD),
            Ok(Some(Signal::Wake))
        ),
        "renaming the theme folder into a watched folder must wake the worker"
    );
    drop(woken);
    fixture.cleanup();
}

#[test]
fn filtered_directory_ignores_unrelated_saves_and_notices_atomic_rename() {
    let fixture = Fixture::new("filtered-wake");
    let dir = fixture.path();
    let (wake, woken) = async_channel::unbounded();
    let _waker = start(
        vec![DirWatch {
            dir: dir.into(),
            filter: Some("kdeglobals".into()),
        }],
        UNREACHED_TICK,
        wake,
    )
    .unwrap();
    let temporary = dir.join("kdeglobals.QSaveFile");
    fixture.write(&temporary, "[General]\nAccentColor=10,11,12");
    assert!(matches!(
        receive(&woken, Instant::now() + Duration::from_millis(80)),
        Ok(None)
    ));
    std::fs::rename(temporary, dir.join("kdeglobals")).unwrap();
    assert!(matches!(
        receive(&woken, Instant::now() + GUARD),
        Ok(Some(Signal::Wake))
    ));
    fixture.cleanup();
}

#[test]
fn filtered_parent_creation_arms_a_new_gtk_directory_without_waking() {
    let fixture = Fixture::new("new-gtk-watch");
    let config = fixture.path();
    let gtk = config.join("gtk-4.0");
    let (wake, woken) = async_channel::unbounded();
    let waker = start(
        vec![
            DirWatch {
                dir: config.into(),
                filter: Some("kdeglobals".into()),
            },
            DirWatch {
                dir: gtk.clone(),
                filter: None,
            },
        ],
        UNREACHED_TICK,
        wake,
    )
    .unwrap();
    fixture.mkdir(&gtk);
    assert!(matches!(
        receive(&woken, Instant::now() + Duration::from_millis(80)),
        Ok(None)
    ));
    let woke = (0..10).any(|_| {
        fixture.write(
            &gtk.join("gtk.css"),
            "@define-color window_bg_color #ffffff;",
        );
        matches!(
            receive(&woken, Instant::now() + Duration::from_millis(100)),
            Ok(Some(Signal::Wake))
        )
    });
    drop(waker);
    fixture.cleanup();
    assert!(
        woke,
        "the filtered parent event must arm the new GTK directory"
    );
}
