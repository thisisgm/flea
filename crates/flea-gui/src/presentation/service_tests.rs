use super::{Service, Sources};
use std::{path::PathBuf, sync::mpsc, time::Duration};

// A tick no test run reaches, so only a folder event can make the worker publish.
const UNREACHED_TICK: Duration = Duration::from_secs(3600);
// Turns a swap the worker never saw into a failure instead of a hang.
const GUARD: Duration = Duration::from_secs(10);

// Omarchy swaps the whole theme folder; its wake alone publishes the swapped-in theme, never the gap (THEME-GLASS, native2 GPUI 475 ms, v0.3.12 27 ms).
#[test]
fn theme_glass_a_theme_folder_swap_publishes_the_swapped_in_theme() {
    let fixture = crate::presentation::fixture::Fixture::new("swap");
    let dir = fixture.path().to_path_buf();
    let theme = dir.join("current/theme");
    let colors =
        |background: &str| format!("background = \"{background}\"\nforeground = \"#c0c0c0\"\n");
    fixture.write(&theme.join("colors.toml"), colors("#101010"));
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
    let (arm, before_arm) = mpsc::channel();
    let (service, _) = Service::start_with(
        Sources::at(inputs, dir.join("fc-match")),
        UNREACHED_TICK,
        move || before_arm.recv_timeout(GUARD).unwrap(),
    );
    let mut arm = Some(arm);
    let reader = service.subscribe();
    let (forward, published) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(snapshot) = reader.recv_blocking() {
            if forward.send(snapshot.theme.background).is_err() {
                return;
            }
        }
    });
    published
        .recv_timeout(GUARD)
        .expect("the reader got no first snapshot");
    for (round, background) in ["#202020", "#303030", "#404040", "#505050"]
        .into_iter()
        .enumerate()
    {
        let next = dir.join(format!("next-{round}"));
        fixture.write(&next.join("colors.toml"), colors(background));
        fixture.check(&theme).unwrap();
        std::fs::rename(&theme, dir.join(format!("old-{round}"))).unwrap();
        std::fs::rename(&next, &theme).unwrap();
        if let Some(arm) = arm.take() {
            arm.send(()).unwrap();
        }
        let want = crate::palette::Theme::from_text_observed(&colors(background))
            .0
            .background;
        assert_eq!(
            published
                .recv_timeout(GUARD)
                .expect("a theme folder swap published nothing without a stat tick"),
            want,
            "swap {round} published something other than {background}"
        );
    }
    drop(service);
    fixture.cleanup();
}

// The window's presentation reader ends when the worker dies, and a later subscribe still answers.
#[test]
fn m9_integ_g05_presentation_worker_exit_closes_every_reader() {
    let sources = Sources::at(
        std::array::from_fn(|_| PathBuf::from("/proc/self/flea-m9-absent-input")),
        PathBuf::from("/proc/self/flea-m9-no-cache/entry"),
    );
    let (service, initial) =
        Service::start_with(sources, super::TICK, || panic!("the watcher dies"));
    let reader = service.subscribe();
    let (report, outcome) = mpsc::channel();
    std::thread::spawn(move || {
        let first = reader.recv_blocking().ok();
        let _ = report.send((first, reader.recv_blocking().is_err()));
    });
    let (first, closed) = outcome
        .recv_timeout(Duration::from_secs(10))
        .expect("the reader blocked on a dead presentation worker");
    assert!(
        first == Some(initial.clone()),
        "the buffered snapshot was lost"
    );
    assert!(closed, "the reader stayed open after the worker died");
    let late = service.subscribe();
    assert!(
        late.try_recv().ok() == Some(initial),
        "a late subscribe lost the current snapshot"
    );
}

// A reader that subscribes after the worker died gets the current snapshot and a closed channel, never a wait.
#[test]
fn m9_integ_g05_a_subscribe_after_the_worker_exit_still_closes() {
    let sources = Sources::at(
        std::array::from_fn(|_| PathBuf::from("/proc/self/flea-m9-absent-input")),
        PathBuf::from("/proc/self/flea-m9-no-cache/entry"),
    );
    let (die, dying) = mpsc::channel::<()>();
    let (service, initial) = Service::start_with(sources, super::TICK, move || {
        let _ = dying.recv();
        panic!("the watcher dies")
    });
    let closes = |reader: async_channel::Receiver<super::Snapshot>| {
        let (report, outcome) = mpsc::channel();
        std::thread::spawn(move || {
            let first = reader.recv_blocking().ok();
            let _ = report.send((first, reader.recv_blocking().is_err()));
        });
        outcome.recv_timeout(Duration::from_secs(10))
    };
    let before = service.subscribe();
    die.send(()).unwrap();
    // The earlier reader closing proves the worker's exit ran before the next subscribe.
    assert_eq!(
        closes(before).map(|(first, closed)| (first == Some(initial.clone()), closed)),
        Ok((true, true))
    );
    let (first, closed) = closes(service.subscribe())
        .expect("a reader that subscribed after the worker died waited forever");
    assert!(
        first == Some(initial),
        "the late reader lost the current snapshot"
    );
    assert!(closed, "the late reader stayed open after the worker died");
}

#[test]
fn unreadable_required_input_after_omarchy_toggle_is_read_once() {
    use super::{worker::Worker, Signal};
    use crate::presentation::{fixture::Fixture, source::INPUT_CAP};

    let fixture = Fixture::new("unreadable-after-toggle");
    let dir = fixture.path();
    let omarchy = dir.join("omarchy");
    let required = dir.join("colors.toml");
    fixture.write(&required, vec![b'x'; INPUT_CAP + 1]);
    fixture.mkdir(&omarchy);
    let sources = Sources::at(
        std::array::from_fn(|at| {
            if at == 0 {
                required.clone()
            } else {
                PathBuf::new()
            }
        }),
        dir.join("fc-match"),
    )
    .with_omarchy(omarchy);
    let (service, _) = Service::start_with(
        Sources::at(
            std::array::from_fn(|_| PathBuf::new()),
            dir.join("other-cache"),
        ),
        UNREACHED_TICK,
        || {},
    );
    let (sender, stopping) = async_channel::unbounded();
    let (report, errors) = mpsc::channel();
    let worker = Worker {
        state: service.state.clone(),
        seen: sources.stamps(),
        sources,
        inputs: Default::default(),
        reported: Default::default(),
        retry: false,
        appearance: None,
        portal: None,
        omarchy: false,
        watching: None,
        tick: Duration::from_millis(30),
        stopping,
        sender: sender.clone(),
    };
    let thread = std::thread::spawn(move || {
        worker.run(|error| {
            let _ = report.send(error.kind());
        })
    });
    sender.try_send(Signal::Filesystem).unwrap();
    let first = errors.recv_timeout(GUARD);
    let repeat = errors.recv_timeout(Duration::from_millis(250));
    let _ = sender.try_send(Signal::Stop);
    thread.join().unwrap();
    drop(service);
    fixture.cleanup();
    assert_eq!(first.unwrap(), std::io::ErrorKind::InvalidData);
    assert_eq!(repeat, Err(mpsc::RecvTimeoutError::Timeout));
}

// Omarchy's own theme wins there, so the desktop portal is never asked and a switch to Omarchy stops it.
#[test]
fn omarchy_starts_no_portal_worker_and_a_switch_to_it_ends_the_running_one() {
    use crate::presentation::fixture::Fixture;

    let fixture = Fixture::new("portal-omarchy");
    let dir = fixture.path();
    let sources = Sources::from_dirs(dir.join("home"), dir.join("config"), dir.join("state"));
    let (sender, signals) = async_channel::unbounded();
    let (running, _, reply) = super::launch_portal(&sources, &sender);
    assert!(running.is_some() && reply.is_some());
    assert_eq!(sender.sender_count(), 2, "the portal worker holds a sender");
    fixture.mkdir(&dir.join("home/.local/state/omarchy"));
    let (replaced, appearance, reply) = super::launch_portal(&sources, &sender);
    assert!(replaced.is_none() && appearance.is_none() && reply.is_none());
    drop(running);
    drop(sender);
    let closed = crate::presentation::wake::receive(&signals, std::time::Instant::now() + GUARD);
    assert!(closed.is_err(), "the replaced worker's thread is still up");
    fixture.cleanup();
}
