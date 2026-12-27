use super::*;

#[test]
fn an_oversized_gtk_stylesheet_does_not_block_live_font_updates() {
    const CHILD: &str = "FLEA_GUI_OVERSIZED_GTK_CHILD";
    const BEFORE_REWRITE: &str = "gtk.css has not been rewritten since its first refusal";
    let thread = std::thread::current();
    let name = thread.name().unwrap();
    if std::env::var(CHILD).as_deref() != Ok(name) {
        let output = Command::new("timeout")
            .arg("60s")
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env(CHILD, name)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed;"),
            "{stdout}\n{stderr}"
        );
        let refusals = |log: &str| {
            log.lines()
                .filter(|line| {
                    line.starts_with("flea-gui: presentation input: ")
                        && line.ends_with("/gtk.css: presentation input exceeds 64 KiB")
                })
                .count()
        };
        let (before, _) = stderr.split_once(BEFORE_REWRITE).unwrap();
        assert_eq!(refusals(before), 1, "{stderr}");
        assert_eq!(refusals(&stderr), 2, "{stderr}");
        return;
    }

    let fixture = crate::presentation::fixture::Fixture::new("oversized-gtk");
    let dir = fixture.path();
    let sheet = dir.join("gtk.css");
    let settings = dir.join("settings.ini");
    fixture.write(
        &sheet,
        "@define-color window_bg_color #223344; @define-color window_fg_color #ffffff;",
    );
    fixture.write(&settings, "[Settings]\ngtk-font-name=Noto Sans 10\n");
    let inputs = std::array::from_fn(|at| match at {
        GTK_CSS => sheet.clone(),
        GTK_SETTINGS => settings.clone(),
        _ => dir.join("absent"),
    });
    let (service, initial) = Service::start_with(
        Sources::at(inputs, dir.join("fc-match")),
        Duration::from_millis(50),
        || {},
    );
    assert!(initial.parsed.0);
    assert_eq!(initial.fonts.base, 13);
    let reader = service.subscribe();
    reader.try_recv().unwrap();
    let (forward, published) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(snapshot) = reader.recv_blocking() {
            if forward.send(snapshot).is_err() {
                break;
            }
        }
    });

    let update_font = |size| {
        fixture.replace(
            &settings,
            format!("[Settings]\ngtk-font-name=Noto Sans {size}px\n"),
        );
        let updated = published
            .recv_timeout(Duration::from_secs(10))
            .expect("an oversized GTK stylesheet blocked a font update");
        assert_eq!(updated.fonts.base, size);
        assert!(updated.theme.background == initial.theme.background);
    };
    fixture.replace(&sheet, " ".repeat(INPUT_CAP + 1));
    update_font(18);
    update_font(20);
    update_font(22);
    eprintln!("{BEFORE_REWRITE}");
    fixture.replace(&sheet, " ".repeat(INPUT_CAP + 2));
    update_font(24);
    drop(service);
    fixture.cleanup();
}

#[test]
fn a_recovered_gtk_input_logs_a_recurring_symlink_loop() {
    const CHILD: &str = "FLEA_GUI_GTK_SYMLINK_LOOP_CHILD";
    const RECOVERED: &str = "settings.ini recovered from a symlink loop";
    let thread = std::thread::current();
    let name = thread.name().unwrap();
    if std::env::var(CHILD).as_deref() != Ok(name) {
        let output = Command::new("timeout")
            .arg("60s")
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env(CHILD, name)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed;"),
            "{stdout}\n{stderr}"
        );
        let refusals = |log: &str| {
            log.lines()
                .filter(|line| {
                    line.starts_with("flea-gui: presentation input: ")
                        && line.contains("/settings.ini: ")
                })
                .count()
        };
        let (before, _) = stderr.split_once(RECOVERED).unwrap();
        assert_eq!(refusals(before), 1, "{stderr}");
        assert_eq!(refusals(&stderr), 2, "{stderr}");
        return;
    }

    let fixture = crate::presentation::fixture::Fixture::new("gtk-symlink-loop");
    let dir = fixture.path();
    let settings = dir.join("settings.ini");
    let next = dir.join("next.ini");
    fixture.write(&settings, "[Settings]\ngtk-font-name=Noto Sans 18px\n");
    let sources = sources(std::array::from_fn(|at| match at {
        GTK_SETTINGS => settings.clone(),
        _ => dir.join("absent"),
    }));
    let (service, initial) = Service::start_with(sources, Duration::from_millis(50), || {});
    assert_eq!(initial.fonts.base, 18);
    let reader = service.subscribe();
    reader.try_recv().unwrap();

    let refuse = || {
        fixture.check(&next).unwrap();
        std::os::unix::fs::symlink("settings.ini", &next).unwrap();
        std::fs::rename(&next, &settings).unwrap();
        assert!(std::fs::metadata(&settings).is_err());
        assert_eq!(reader.recv_blocking().unwrap().fonts.base, 12);
    };
    refuse();
    fixture.write(&next, "[Settings]\ngtk-font-name=Noto Sans 20px\n");
    std::fs::rename(&next, &settings).unwrap();
    assert_eq!(reader.recv_blocking().unwrap().fonts.base, 20);
    eprintln!("{RECOVERED}");
    refuse();
    drop(service);
    fixture.cleanup();
}
