//! Real event-loop refusal stays bounded and cannot publish a picker result.
use super::super::picker::Children;
use super::super::tests::fixture::{Fake, Root};
use super::{finish_opening, open_picker, open_with, reload_face, run, PickLaunch, PickerSetup};
use crate::window::locale::Service;
use gpui::TestAppContext;
use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::{process::Command, rc::Rc, time::Duration};

#[gpui::test]
fn picker_open_applies_settings_during_window_build(cx: &mut TestAppContext) {
    let root = Root::new();
    let reply = root.reply();
    let launch = PickLaunch::resolve(
        Some(r#"{"folder":"/d"}"#),
        reply.to_str().expect("utf-8 reply path"),
        None,
    )
    .expect("valid picker launch");
    let (service, locale) =
        Service::static_for_test(std::sync::Arc::new(crate::test_catalogs::english()));
    let settings = flea::uistate::from_file(r#"{"pickerView":"grid"}"#);
    let children = Children {
        checks: Box::new(Fake::new()),
        listing: Box::new(Fake::new()),
    };
    let failure = Rc::new(Cell::new(false));
    let before_prepare = Rc::new(RefCell::new(None::<String>));
    let after_prepare = Rc::new(RefCell::new(None::<String>));
    let prepare_calls = Rc::new(Cell::new(0usize));
    let seen_before = Rc::clone(&before_prepare);
    let seen_after = Rc::clone(&after_prepare);
    let calls = Rc::clone(&prepare_calls);
    let handle = Rc::new(RefCell::new(None));
    let captured = Rc::clone(&handle);
    cx.update(|cx| {
        cx.set_global(crate::state::constructor_fixture::NoSettingsWorker);
        open_picker(
            PickerSetup {
                launch,
                service,
                locale,
                settings,
                ipc_events: None,
            },
            Rc::clone(&failure),
            move |launch, locale, prepare, cx| {
                let opening = open_with(
                    launch,
                    locale,
                    children,
                    Box::new(move |picker, window, cx| {
                        *seen_before.borrow_mut() =
                            Some(picker.browse.listing.read(cx).view_mode().to_owned());
                        calls.set(calls.get() + 1);
                        prepare(picker, window, cx);
                        *seen_after.borrow_mut() =
                            Some(picker.browse.listing.read(cx).view_mode().to_owned());
                    }),
                    cx,
                );
                let captured = Rc::clone(&captured);
                cx.spawn(async move |_| {
                    let opened = opening.await;
                    if let Ok(window) = opened {
                        *captured.borrow_mut() = Some(window);
                    }
                    opened
                })
            },
            cx,
        );
    });
    cx.run_until_parked();
    assert!(!failure.get(), "the picker window must open");
    assert_eq!(
        prepare_calls.get(),
        1,
        "open_with must run prepare during window build"
    );
    assert_eq!(
        before_prepare.borrow().as_deref(),
        Some("list"),
        "picker starts on the default view before prepare runs"
    );
    assert_eq!(
        after_prepare.borrow().as_deref(),
        Some("grid"),
        "open_picker prepare closure must apply settings before the first frame"
    );
    let window = handle.borrow_mut().take().expect("opened picker window");
    cx.update(|cx| {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    });
    cx.run_until_parked();
}

#[test]
fn picker_reload_reads_the_new_text_size_and_falls_back_on_error() {
    let fonts = crate::presentation::Fonts {
        omarchy: false,
        family: "JetBrainsMono Nerd Font".into(),
        base: 12,
        body: 12,
        body_small: 11,
        caption: 10,
    };
    let settled = flea::uistate::from_file("{}");
    let launched = fonts.typeface(&settled);
    let updated = flea::jsondoc::parse(r#"{"display":{"textSize":{"mode":16}}}"#).unwrap();
    let loaded = crate::window::startup::Settings::from_json(updated.clone());
    let face = reload_face(&fonts, &settled, Ok(loaded));
    assert_eq!(f32::from(face.base), 16.);
    assert_ne!(face, launched, "a text size changed since launch is kept");
    assert_eq!(face, fonts.typeface(&updated));
    let fallback = reload_face(&fonts, &settled, Err("ui-state failed".into()));
    assert_eq!(fallback, launched, "a failed reload keeps the launch face");
}

#[test]
fn sol_gap64_picker_open_refusal_quits_its_running_loop_without_a_reply() {
    const TEST: &str = "g2::picker_portal::launch::gap64_tests::sol_gap64_picker_open_refusal_quits_its_running_loop_without_a_reply";
    const CHILD: &str = "FLEA_GAP64_PICKER_LOOP_CHILD";
    if let Ok(arm) = std::env::var(CHILD) {
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(5));
            std::process::exit(77);
        });
        if arm == "failure" {
            let reply =
                std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join("reply.json");
            let launch = PickLaunch::resolve(Some("{}"), reply.to_str().unwrap(), None).unwrap();
            let (service, locale) =
                Service::launch_with(crate::test_catalogs::english_paths(), || {}).unwrap();
            let code = run(
                launch,
                service,
                locale,
                gpui_platform::application().with_windowing(gpui::WindowingRequest::Headless),
                |_, _, _, _| gpui::Task::ready(Err("gap64-picker device=diagnostic-test".into())),
            );
            assert!(
                !reply.exists(),
                "the production launch cannot publish a reply on refusal"
            );
            std::process::exit(code);
        }
        let failed = Rc::new(Cell::new(false));
        let failure = Rc::clone(&failed);
        gpui_platform::application()
            .with_windowing(gpui::WindowingRequest::Headless)
            .run(move |cx| {
                cx.spawn(async move |cx| {
                    cx.update(|cx| {
                        let catalog = crate::test_catalogs::english();
                        let opened = if arm == "success" {
                            Ok("window")
                        } else {
                            Err("gap64-picker device=diagnostic-test".into())
                        };
                        match finish_opening(opened, &catalog, cx) {
                            Ok(window) => {
                                assert_eq!(window, "window");
                                cx.quit();
                            }
                            Err(()) => failure.set(true),
                        }
                    });
                })
                .detach();
            });
        std::process::exit(i32::from(failed.get()));
    }
    let root = std::env::temp_dir().join(format!("flea-gap64-picker-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
    // A stand-in notify-send records the portal launch's desktop notice, so a test run never shows a real one.
    let notices = root.join("notice.log");
    std::fs::create_dir(root.join("bin")).unwrap();
    let stand_in = root.join("bin/notify-send");
    std::fs::write(
        &stand_in,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n",
            notices.display()
        ),
    )
    .unwrap();
    flea::executable_file::write(&stand_in, &std::fs::read(&stand_in).unwrap(), 0o700).unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", TEST, "--nocapture"])
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", root.join("bin").display()),
        )
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("HYPRLAND_INSTANCE_SIGNATURE");
    for (key, name) in [
        ("HOME", "home"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_RUNTIME_DIR", "runtime"),
    ] {
        let directory = root.join(name);
        std::fs::create_dir(&directory).unwrap();
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
        command.env(key, directory);
    }
    for (arm, expected) in [("success", 0), ("failure", 1)] {
        let output = command.env(CHILD, arm).output().unwrap();
        assert_eq!(output.status.code(), Some(expected), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            error.matches("gap64-picker device=diagnostic-test").count(),
            usize::from(arm == "failure"),
            "{error}"
        );
        assert!(!root.join("home/reply.json").exists());
        let notice = std::fs::read_to_string(&notices).unwrap_or_default();
        let wanted_notice = if arm == "failure" {
            "--app-name=Flea\n--urgency=critical\n--icon=com.thisisgm.flea\nNo graphics driver could open Flea\n\
             Install or repair vulkan-swrast and mesa, or run flea --tui in a terminal.\n"
        } else {
            ""
        };
        assert_eq!(notice, wanted_notice, "{arm}: {error}");
    }
    std::fs::remove_dir_all(root).unwrap();
}
