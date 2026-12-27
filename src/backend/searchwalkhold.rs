// Test seam: parks one walk thread at a chosen directory until released, so a cancel or a close lands mid-walk.
use crate::backend::searchwalk::WalkProbes;
use std::path::Path;

impl WalkProbes {
    // Arms the hold on this walk's own probes; the walk sends `parked` once blocked.
    pub(crate) fn test_hold_walk_at(
        &self,
        at: usize,
    ) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (parked_tx, parked_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        *self.hold.lock().unwrap() = Some(WalkHold {
            at,
            dir: None,
            late: false,
            parked: parked_tx,
            release: release_rx,
        });
        (parked_rx, release_tx)
    }

    // Arms the hold on the directory named `dir` instead of a count, so which directory parks never races the threads.
    pub(crate) fn test_hold_walk_in(
        &self,
        dir: &str,
    ) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (parked_rx, release_tx) = self.test_hold_walk_at(usize::MAX);
        if let Some(hold) = self.hold.lock().unwrap().as_mut() {
            hold.dir = Some(dir.to_string());
        }
        (parked_rx, release_tx)
    }

    // Arms the hold after the directory named `dir` is read and before its rows land, where a cancel can still come between.
    pub(crate) fn test_hold_walk_late_in(
        &self,
        dir: &str,
    ) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let held = self.test_hold_walk_in(dir);
        if let Some(hold) = self.hold.lock().unwrap().as_mut() {
            hold.late = true;
        }
        held
    }
}

// Parks one walk after opening the named directory or reaching the requested count.
pub(crate) fn hold_walk_if_due(
    slot: &std::sync::Mutex<Option<WalkHold>>,
    opened: usize,
    dir: &Path,
    late: bool,
) {
    let mut slot = slot.lock().unwrap();
    let due = slot.as_ref().is_some_and(|hold| {
        let named = hold
            .dir
            .as_deref()
            .is_some_and(|name| dir.file_name() == Some(std::ffi::OsStr::new(name)));
        hold.late == late && (opened >= hold.at || named)
    });
    if due {
        let hold = slot.take().unwrap();
        drop(slot);
        let _ = hold.parked.send(());
        let _ = hold.release.recv();
    }
}

// Test seam: holds the walk once it has opened `at` directories until released, so close lands mid-walk.
pub(crate) struct WalkHold {
    at: usize,
    dir: Option<String>,
    late: bool,
    parked: std::sync::mpsc::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
}

// Tests waiting for a walk or tag landing keep recursive notifications distinct from that completion.
pub(crate) fn wait_landed(
    rx: &std::sync::mpsc::Receiver<crate::backend::events::Event>,
    timeout: std::time::Duration,
) {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
            Ok(crate::backend::events::Event::SearchWalked) => return,
            Ok(crate::backend::events::Event::SearchDelta(_)) => {}
            _ => panic!("the expected search walk or tag landing did not arrive"),
        }
    }
}

// Once the walk is done, wait for its final send and consume every queued progress wake through that landing.
pub(crate) fn wait_walk_landed(
    rx: &std::sync::mpsc::Receiver<crate::backend::events::Event>,
    session: &crate::backend::searchsession::Session,
    timeout: std::time::Duration,
    skip: fn(&crate::backend::events::Event) -> bool,
) {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let event = rx
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("the walk lands");
        if !matches!(event, crate::backend::events::Event::SearchWalked) {
            assert!(
                skip(&event),
                "the walk announces itself, not {}",
                event_name(&event)
            );
        } else if session.walk_done.load(std::sync::atomic::Ordering::Acquire) {
            while !session
                .probes
                .landing_sent
                .load(std::sync::atomic::Ordering::Acquire)
            {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the walk sends its landing"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            for event in rx.try_iter() {
                assert!(
                    matches!(event, crate::backend::events::Event::SearchWalked) || skip(&event),
                    "only expected events follow walk progress, not {}",
                    event_name(&event)
                );
            }
            return;
        }
    }
}

// Names an unexpected event in a failed landing wait, so a flake says which source raced the walk.
pub(crate) fn event_name(event: &crate::backend::events::Event) -> String {
    use crate::backend::events::Event;
    match event {
        Event::Contents(_) => "Contents".into(),
        Event::ContentsRows(_) => "ContentsRows".into(),
        Event::Git(_) => "Git".into(),
        Event::Request(line) => format!("Request({line})"),
        Event::Nearby { .. } => "Nearby".into(),
        Event::Thumb(_) => "Thumb".into(),
        Event::DirSize(_) => "DirSize".into(),
        Event::FsInfo(_) => "FsInfo".into(),
        Event::Op(_) => "Op".into(),
        Event::List(_) => "List".into(),
        Event::Rows(_) => "Rows".into(),
        Event::QuitScan => "QuitScan".into(),
        Event::Flash(_) => "Flash".into(),
        Event::HiddenChanged(wd) => format!("HiddenChanged({wd})"),
        Event::WatchOverflow => "WatchOverflow".into(),
        Event::PeekOverflow(_) => "PeekOverflow".into(),
        Event::Changed(wd) => format!("Changed({wd})"),
        Event::Unmounted(wd) => format!("Unmounted({wd})"),
        Event::Vanished(wd) => format!("Vanished({wd})"),
        Event::Gone(_) => "Gone".into(),
        Event::RowsRecovered(_) => "RowsRecovered".into(),
        Event::PollChanged(path) => format!("PollChanged({})", path.display()),
        Event::AbandonWatch(wd) => format!("AbandonWatch({wd})"),
        Event::PeekArmed(wd, path, _) => format!("PeekArmed({wd}, {})", path.display()),
        Event::PeekHiddenChanged(wd) => format!("PeekHiddenChanged({wd})"),
        Event::PeekChanged(wd) => format!("PeekChanged({wd})"),
        Event::PeekResult(_) => "PeekResult".into(),
        Event::PeekGone(wd) => format!("PeekGone({wd})"),
        Event::SearchWalked => "SearchWalked".into(),
        Event::SearchDelta(token) => format!("SearchDelta({token})"),
        Event::SearchHeld => "SearchHeld".into(),
        Event::SearchReady => "SearchReady".into(),
        Event::SearchRefresh => "SearchRefresh".into(),
        Event::ReadError(_) => "ReadError".into(),
        Event::Closed => "Closed".into(),
    }
}

// The `skip` for a landing wait that may meet the walk's own recursive notifications.
pub(crate) fn is_delta(event: &crate::backend::events::Event) -> bool {
    matches!(event, crate::backend::events::Event::SearchDelta(_))
}

// A joined walk has sent every event, so its landing and any progress queued before it are taken together.
pub(crate) fn take_joined_walk(
    rx: &std::sync::mpsc::Receiver<crate::backend::events::Event>,
    timeout: std::time::Duration,
) {
    wait_landed(rx, timeout);
    while let Ok(event) = rx.try_recv() {
        assert!(
            matches!(
                event,
                crate::backend::events::Event::SearchWalked
                    | crate::backend::events::Event::SearchDelta(_)
            ),
            "only walk events follow a joined walk"
        );
    }
}

pub(crate) fn assert_no_landing(
    rx: &std::sync::mpsc::Receiver<crate::backend::events::Event>,
    timeout: std::time::Duration,
) {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
            Ok(crate::backend::events::Event::SearchDelta(_)) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return,
            _ => panic!("an unexpected search walk or tag landing arrived"),
        }
    }
}

pub(crate) struct ReadHold {
    dir: String,
    after: usize,
    parked: std::sync::mpsc::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
}

impl WalkProbes {
    pub(crate) fn test_hold_scan_in(
        &self,
        dir: &str,
        after: usize,
    ) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (parked, wait) = std::sync::mpsc::channel();
        let (release, resume) = std::sync::mpsc::channel();
        *self.read_hold.lock().unwrap() = Some(ReadHold {
            dir: dir.to_string(),
            after,
            parked,
            release: resume,
        });
        (wait, release)
    }
}

pub(crate) fn hold_read_if_due(
    slot: &std::sync::Mutex<Option<ReadHold>>,
    dir: &Path,
    count: usize,
) {
    let due = slot.lock().unwrap().as_ref().is_some_and(|hold| {
        dir.file_name() == Some(std::ffi::OsStr::new(&hold.dir)) && count >= hold.after
    });
    let hold = if due {
        slot.lock().unwrap().take()
    } else {
        None
    };
    if let Some(hold) = hold {
        let _ = hold.parked.send(());
        let _ = hold.release.recv();
    }
}
