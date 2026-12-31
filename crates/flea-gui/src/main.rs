use flea_gui::{
    driver_notice::DriverNotice,
    ipc::server::Server,
    presentation,
    window::{
        self,
        locale::{Service, Snapshot},
        startup::{self, Arguments, Launch},
        startup_work::StartupWork,
    },
};
use gpui::App;
use std::{cell::Cell, io::Write, rc::Rc};

mod backend_log;
mod fd_table;
mod refusal;
mod renderer;

#[cfg(test)]
mod renderer_tests;

#[cfg(test)]
mod backend_log_tests;

// Override MALLOC_ARENA_MAX to bound retained heap while the UI and workers share two arenas.
const GUI_ARENA_MAX: i32 = 2;
// Keep refused-startup cleanup bounded so a wedged compositor cannot hang the exit path.
const REFUSED_GLASS_STOP_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

fn finish_opening<T>(result: Result<T, String>, notice: &DriverNotice) -> T {
    match result {
        Ok(window) => window,
        Err(error) => {
            renderer::unavailable(&error, &backend_log::take_refusals(), notice);
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            if !window::glass_tag::stop_within(REFUSED_GLASS_STOP_WAIT) {
                eprintln!("flea-gui: compositor glass cleanup timed out during startup refusal");
                let _ = std::io::stderr().flush();
            }
            refusal::end(renderer::UNAVAILABLE);
        }
    }
}

fn locale_failed(error: std::io::Error) -> ! {
    eprintln!("flea-gui: {error}");
    refusal::end(2);
}

fn startup_failed(locale: &Snapshot, key: &str, error: &str) -> ! {
    eprintln!("flea-gui: {}", locale.catalog.tr_args(key, &[error]));
    refusal::end(2);
}

fn validate_args(args: &Arguments) -> Result<(), String> {
    if let Some(select) = args.select.as_deref() {
        flea::trash_uri::validate_select_uri(select)?;
    }
    if let Some(path) = args.path.as_deref() {
        flea::trash_uri::validate_startup_uri(path)?;
    }
    Ok(())
}

fn prepare_window(
    mut args: Arguments,
    unlock: Option<String>,
) -> Result<(Launch, StartupWork, Server), (&'static str, String)> {
    let settings = startup::load_settings().map_err(|error| ("window.settings_failed", error))?;
    let cwd =
        std::env::current_dir().map_err(|error| ("window.settings_failed", error.to_string()))?;
    args.absolutize(&cwd);
    let home = std::env::var("HOME")
        .ok()
        .filter(|home| !home.is_empty())
        .unwrap_or_else(|| "/".into());
    let server = flea::ipc::endpoint::runtime()
        .and_then(|runtime| Server::bind(&runtime))
        .map_err(|error| ("ipc.start_failed", error.to_string()))?;
    let mut launch = Launch::resolve(settings, args, &home);
    launch.unlock = unlock;
    let work = StartupWork::start(&launch);
    Ok((launch, work, server))
}

fn opengl_backend_value(value: Option<&str>) -> bool {
    value.is_some_and(|raw| {
        let trimmed = raw.trim();
        trimmed.eq_ignore_ascii_case("opengl") || trimmed.eq_ignore_ascii_case("gl")
    })
}

fn opengl_requested() -> bool {
    opengl_backend_value(std::env::var("FLEA_GPUI_BACKEND").ok().as_deref())
}

// Vulkan instance creation is the slowest step of opening a window, so it overlaps the setup that follows,
// unless the operator explicitly asked for OpenGL.
fn prewarm_gpu() {
    if !opengl_requested() {
        gpui_platform::prewarm_gpu();
    }
}

fn main() {
    fd_table::pregrow();
    flea::heap::pin_mmap_threshold();
    flea::heap::cap_arenas(GUI_ARENA_MAX);

    let unlock_device = std::env::var("FLEA_UNLOCK")
        .ok()
        .filter(|value| !value.is_empty());
    // Consume the one-window request so child processes do not inherit it.
    // SAFETY: Runs on the sole startup thread in main() before GPUI or any service spawns threads.
    unsafe { std::env::remove_var("FLEA_UNLOCK") };
    let warm = std::env::var(flea::launch_child::WARM_PID)
        .map_or_else(|_| Vec::new(), |pids| flea::launch_child::parse(&pids));
    // SAFETY: The startup thread still owns the environment exclusively.
    unsafe { std::env::remove_var(flea::launch_child::WARM_PID) };
    let prefetch_list = flea::userfile::env_dir(flea::prefetch::LIST_ENV);
    let prefetch_shell = std::env::var(flea::prefetch::SHELL_ENV)
        .ok()
        .and_then(|pid| pid.parse::<u32>().ok());
    if let (Some(list), Some(shell_pid)) = (prefetch_list.as_ref(), prefetch_shell)
        && shell_pid == std::process::id()
    {
        // Remove SHELL_ENV before spawning the backend so recording runs after Frame 1 present
        // (capturing Vulkan, Mesa, and font pages) rather than at early first_rows_sent().
        // SAFETY: Still on the sole startup thread before any worker or GPUI thread starts.
        unsafe { std::env::remove_var(flea::prefetch::SHELL_ENV) };
        window::set_prefetch_target(list.clone(), shell_pid);
    }
    // Take XDG_ACTIVATION_TOKEN and WAYLAND_SOCKET while still single-threaded so prewarm_gpu()
    // can run after startup threads without racing C getenv or leaking them to child processes.
    gpui_platform::take_startup_environment();
    // The launcher's helper is already reading pages ahead; a window started on its own does that itself.
    let warmed = !warm.is_empty();
    if warmed {
        std::thread::spawn(move || flea::launch_child::reap(&warm));
    }
    // A path argument that is not UTF-8 arrives as its exact text, see docs/architecture/exact-names.md.
    let words: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|word| flea::bytename::path_text(std::path::Path::new(&word)).into_owned())
        .collect();
    if let Some(status) = flea_gui::g2::media_preview::dispatch(&words)
        .or_else(|| flea_gui::g2::quick_look_overlay::jail::dispatch(&words))
    {
        std::process::exit(status);
    }
    if let Err(error) = backend_log::install() {
        eprintln!("flea: graphics backend reporting could not start: {error}");
    }
    #[cfg(test)]
    if backend_log_tests::emit_if_requested() {
        return;
    }
    // Page readahead goes first, so the Vulkan and font threads find their pages already on the way in.
    if !warmed {
        let list = prefetch_list.filter(|path| path.is_file());
        let _ = std::thread::Builder::new()
            .name("flea-page-warm".into())
            .spawn(move || flea::prefetch::warm_window(list.as_deref()));
    }
    flea::gvfs_paths::start_discovery();
    let paths = flea::i18n::Paths::default();
    let _ending = refusal::EndOnPanic;
    if words.first().map(String::as_str) == Some("--pick") {
        prewarm_gpu();
        let (service, locale) = Service::launch(paths).unwrap_or_else(|error| locale_failed(error));
        let reply = if words.len() == 2 {
            words[1].as_str()
        } else {
            ""
        };
        let status = flea_gui::g2::picker_portal::launch::main(reply, service, locale);
        if status != 0 {
            refusal::end(status);
        }
        std::process::exit(status);
    }
    let catalogs =
        Service::start_for_current_session(paths).unwrap_or_else(|error| locale_failed(error));
    let args = match Arguments::parse(words.into_iter()) {
        Ok(args) => args,
        Err(error) => {
            let (_, locale) = Service::first(catalogs).unwrap_or_else(|error| locale_failed(error));
            startup_failed(&locale, error.key, &error.argument);
        }
    };
    if let Err(error) = validate_args(&args) {
        eprintln!("flea-gui: {error}");
        refusal::end(2);
    }
    let presenting = match std::thread::Builder::new()
        .name("flea-presentation-startup".into())
        .spawn(presentation::Service::prepare)
    {
        Ok(worker) => worker,
        Err(error) => {
            let (_, locale) = Service::first(catalogs).unwrap_or_else(|error| locale_failed(error));
            startup_failed(&locale, "window.settings_failed", &error.to_string());
        }
    };
    let locale_ready = std::thread::Builder::new()
        .name("flea-locale-startup".into())
        .spawn(move || Service::first(catalogs));
    let opened = std::panic::catch_unwind(|| prepare_window(args, unlock_device));
    // Last, because loading the driver holds the loader's lock, and a thread or a process started meanwhile waits for it.
    prewarm_gpu();
    let (launch, work, server) = match opened {
        Ok(Ok(opened)) => opened,
        Ok(Err((key, error))) => {
            let _ = presenting.join();
            let (_, locale) = match locale_ready {
                Ok(worker) => worker
                    .join()
                    .unwrap_or_else(|_| refusal::end(2))
                    .unwrap_or_else(|e| locale_failed(e)),
                Err(e) => locale_failed(e),
            };
            startup_failed(&locale, key, &error);
        }
        Err(_) => {
            let _ = presenting.join();
            if let Ok(worker) = locale_ready {
                let _ = worker.join();
            }
            refusal::end(2);
        }
    };
    let events = server.events.clone();
    // Main keeps the listener alive through run(); startup exits must release it before process::exit.
    let server = Rc::new(Cell::new(Some(server)));
    let startup_server = Rc::clone(&server);
    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            // Joined inside run() so catalog loading and font resolution overlap gpui_platform::application() setup.
            let (presentation_service, presentation) = match presenting.join() {
                Ok(prepared) => prepared.start(),
                Err(_) => {
                    drop(work);
                    drop(startup_server.take());
                    refusal::end(2);
                }
            };
            cx.set_text_rendering_mode(gpui::TextRenderingMode::Grayscale);
            presentation.install(cx);
            // The UI font loads off the main thread from here, so it overlaps the locale join, window and GPU setup.
            let prewarm_text = cx.text_system().clone();
            let prewarm_font =
                gpui::font(gpui::SharedString::from(presentation.fonts.family.clone()));
            cx.background_executor()
                .spawn(async move {
                    prewarm_text.prewarm_fonts(&[prewarm_font]);
                })
                .detach();
            let (service, locale) = match locale_ready.map(|worker| worker.join()) {
                Ok(Ok(Ok(first))) => first,
                failed => {
                    drop(work);
                    drop(startup_server.take());
                    match failed {
                        Ok(Ok(Err(error))) | Err(error) => locale_failed(error),
                        _ => refusal::end(2),
                    }
                }
            };
            presentation::epoch::launch(&locale.catalog, &presentation.fonts.family, cx);
            let notice = DriverNotice::new(&locale.catalog);
            // Asked only now, because every earlier refusal of the launch would leave Hyprland's rule behind.
            let premap = window::glass_tag::start(presentation.theme.glass);
            let opening = window::open_following(
                launch,
                work,
                locale,
                events,
                premap,
                move |shell, window, cx| {
                    shell.follow_locale(&service, cx);
                    shell.follow_presentation(&presentation_service, window, cx);
                    window::icon_sync::after_first_frame(window, cx);
                },
                cx,
            );
            // The window opens on the first foreground turn and follows locale and presentation from its first frame.
            cx.spawn(async move |cx| {
                let opened = opening.await;
                if opened.is_err() {
                    drop(startup_server.take());
                }
                let _window = finish_opening(opened, &notice);
                cx.update(|cx| cx.activate(true));
            })
            .detach();
        });
    drop(server.take());
    window::glass_tag::stop();
    flea_gui::g2::device_rail::view::teardown_rollbacks();
    flea_gui::g2::doc_preview::reap();
    flea_gui::g2::send_share::settle_stops();
    // A quit can end the event loop before any window drops, so the AirDrop CLI releases its leases here, within the bound.
    use flea_gui::g2::send_share::airdrop_pids;
    airdrop_pids::teardown(airdrop_pids::TEARDOWN);
}

#[cfg(test)]
mod backend_env_tests {
    use super::{opengl_backend_value, validate_args};
    use flea_gui::window::startup::Arguments;

    #[test]
    fn opengl_backend_override_parses_opengl_and_gl_case_insensitively() {
        for yes in ["opengl", "OpenGL", " GL ", "gl"] {
            assert!(opengl_backend_value(Some(yes)), "{yes:?}");
        }
        for no in [None, Some(""), Some("   "), Some("vulkan"), Some("metal")] {
            assert!(!opengl_backend_value(no), "{no:?}");
        }
    }

    #[test]
    fn direct_gui_args_refuse_trash_select_and_unsupported_uris() {
        for words in [
            vec!["--select", "trash:///"],
            vec!["--select", "trash:///dir/item"],
            vec!["--select", "file://remote/tmp/a"],
            vec!["--select", "smb://host/share"],
            vec!["trash:///foo"],
            vec!["file://remote/tmp/a"],
            vec!["smb://host/share"],
            vec!["http://example.com"],
        ] {
            let args = Arguments::parse(words.iter().map(|s| (*s).to_string())).unwrap();
            assert!(validate_args(&args).is_err(), "{words:?}");
        }
        for words in [
            vec!["trash:///"],
            vec!["TRASH://"],
            vec!["file:///tmp/My%20Dir"],
            vec!["file://localhost/tmp/a"],
            vec!["--select", "file:///tmp/a/b"],
            vec!["--select", "/tmp/a/b"],
            vec!["foo:bar"],
            vec!["./smb://host/share"],
        ] {
            let args = Arguments::parse(words.iter().map(|s| (*s).to_string())).unwrap();
            assert_eq!(validate_args(&args), Ok(()), "{words:?}");
        }
    }
}
