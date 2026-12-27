// A send whose server goes silent, or that is cancelled, while it looks at its files before its program starts.
use super::*;
use crate::backend::collide::Policy;
use crate::backend::jobevents;
use crate::backend::jobs::State;
use crate::backend::testdir::TestDir;
use crate::backend::{iomount, localsend};
use flea::ui_logic_send_share::airdrop;
use std::cell::RefCell;
use std::sync::mpsc::{channel, Receiver};

const LIMIT: Duration = Duration::from_secs(10);
const STAND_INS: &str = "FLEA_SEND_STAND_INS";

// What this thread's looks meet, by turn: a send asks each file's size, then each identity, then each folder look.
#[derive(Default)]
struct Turns {
    seen: usize,
    silent: Option<(usize, PathBuf)>,
    held: Option<(usize, Sender<()>, Receiver<()>)>,
    stuck: Option<iomount::StuckGuard>,
}

thread_local! {
    static TURNS: RefCell<Turns> = RefCell::default();
}

// Every look passes here, so a test picks the one its server leaves unanswered.
pub(super) fn turn<T>(
    f: impl FnOnce(&Path) -> T + std::marker::Send + 'static,
) -> impl FnOnce(&Path) -> T + std::marker::Send + 'static {
    let held = TURNS.with_borrow_mut(|turns| {
        let now = turns.seen;
        turns.seen += 1;
        if let Some((_, mount)) = turns.silent.take_if(|(at, _)| *at == now) {
            turns.stuck = Some(iomount::test_hold_stuck(mount));
        }
        turns.held.take_if(|(at, ..)| *at == now)
    });
    move |path: &Path| {
        if let Some((_, started, release)) = held {
            let _ = started.send(());
            let _ = release.recv();
        }
        f(path)
    }
}

// Runs the named test again with stand-ins for the send programs on PATH; that run gets their folder, this one None.
fn stand_ins(test: &str) -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os(STAND_INS) {
        return Some(folder.into());
    }
    let dir = TestDir::new("send-stand-ins");
    dir.script(flea::taildrop_send::OMARCHY, "#!/bin/sh\nshift\nprintf '%s\\n' \"$@\" >> \"${0%/*}/sent\"\n");
    let after_dashes = "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nprintf '%s\\n' \"$@\" >> \"${0%/*}/sent\"\n";
    dir.script(localsend::COMMAND, after_dashes);
    dir.script(airdrop::PROGRAM, &format!("{after_dashes}echo '{{\"event\":\"sent\"}}'\n"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(dir.path().into()).chain(std::env::split_paths(&path))).unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    let run = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--test-threads=1", "--nocapture", &format!("{module}::{test}")])
        .env("PATH", path)
        .env(STAND_INS, dir.path())
        .output()
        .unwrap();
    let report = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    assert!(run.status.success() && report.contains("1 passed"), "{report}");
    None
}

// The paths the stand-ins were given since the last call.
fn sent(programs: &Path) -> Vec<String> {
    let log = programs.join("sent");
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(log);
    text.lines().map(str::to_owned).collect()
}

fn three_files(dir: &TestDir) -> Vec<String> {
    ["a", "b", "c"].map(|name| dir.file(name, "abc").to_string_lossy().into_owned()).into()
}

fn unread(taildrop: bool, paths: &[String]) -> Work {
    let transport = if taildrop { SendTransport::Taildrop } else { SendTransport::LocalSend };
    Work::Send { peer: "192.0.2.7".into(), name: "Phone".into(), paths: paths.into(), request: 9, selection: None, transport }
}

// Hands the loop every message of the send up to its end, as the backend does.
fn settle(ops: &mut Ops, rx: &Receiver<OpMsg>) {
    loop {
        let message = rx.recv_timeout(LIMIT).expect("the send ended");
        jobevents::observe(&mut Vec::new(), ops, &message);
        if matches!(message, OpMsg::JobDone { .. }) {
            return;
        }
    }
}

// Presses Retry on the only job, whose server answers again, and checks that every file reaches the program.
fn retry_sends_all(ops: &mut Ops, rx: &Receiver<OpMsg>, programs: &Path, paths: &[String], case: &str) {
    let job = &ops.jobs.rows[0];
    assert!(job.state == State::Failed, "{case}: {}", job.reason);
    assert!(flea::ui_logic_file_ops::jobs::retryable(&job.reason), "{case}: the card offers no Retry");
    assert!(sent(programs).is_empty(), "{case}: the program started before the server answered");
    let mut out = Vec::new();
    let retry = format!(r#"{{"c":"jobs","op":"retry","id":{}}}"#, job.id);
    jobevents::request(&mut out, ops, &retry);
    let out = String::from_utf8(out).unwrap();
    assert!(!out.contains("joberror"), "{case}: {out}");
    settle(ops, rx);
    let job = &ops.jobs.rows[0];
    assert!(job.state == State::Done && !job.cancelled, "{case}: {}", job.reason);
    assert_eq!((job.done, job.total), (paths.len(), paths.len()), "{case}");
    assert_eq!(sent(programs), paths, "{case}");
}

// The requests a menu sends, on their own workers: the mount holding the sandbox is marked silent, then answers.
#[test]
fn a_send_refused_by_a_silent_server_is_sent_whole_on_retry() {
    let Some(programs) = stand_ins("a_send_refused_by_a_silent_server_is_sent_whole_on_retry") else { return };
    for transport in [SendTransport::Taildrop, SendTransport::LocalSend, SendTransport::AirDrop] {
        let dir = TestDir::new("send-silent-request");
        let paths = three_files(&dir);
        let mount = iomount::mount_table().unwrap().classify_io(dir.path()).0.into_owned();
        let (tx, rx) = channel();
        let (mut ops, mut out) = (Ops::new(tx), Vec::new());
        iomount::mark_stuck(&mount);
        let case = match transport {
            SendTransport::Taildrop => {
                request(
                    &mut out,
                    &mut ops,
                    SendTransport::Taildrop,
                    "NAS".into(),
                    9,
                    "nas".into(),
                    (paths.clone(), 0),
                );
                "taildrop"
            }
            SendTransport::LocalSend => {
                localsend::request(&mut out, &mut ops, "send".into(), "Phone".into(), "192.0.2.7".into(), paths.clone(), 9);
                "localsend"
            }
            SendTransport::AirDrop => {
                let (peer, name) = ("86:08:04:8a:2b:f4".into(), "Phone".into());
                let work = Work::Send { peer, name, paths: paths.clone(), request: 9, selection: None, transport };
                let (job, spec) = (ops.claim_id(), Spec { kind: "send", label: "Sending", target: None });
                ops.jobs.submit(&mut out, job, spec, work, &ops.detached, &ops.tx);
                "airdrop"
            }
        };
        settle(&mut ops, &rx);
        iomount::clear_stuck(&mount);
        assert_eq!(ops.jobs.rows[0].reason, format!("{} is not responding.", mount.display()), "{case}");
        assert!(ops.jobs.rows[0].failed.is_empty(), "{case}: identities were kept before all were read");
        retry_sends_all(&mut ops, &rx, &programs, &paths, case);
    }
}

// Three sizes, three identities, three folder looks: whichever meets the silence, a retry sends all three files.
#[test]
fn silence_at_any_look_leaves_a_retry_with_every_file() {
    let Some(programs) = stand_ins("silence_at_any_look_leaves_a_retry_with_every_file") else { return };
    for (taildrop, at) in [true, false].into_iter().flat_map(|taildrop| (0..9).map(move |at| (taildrop, at))) {
        let case = format!("taildrop: {taildrop}, look {at}");
        let dir = TestDir::new("send-silent-look");
        let paths = three_files(&dir);
        let (tx, rx) = channel();
        let mut ops = Ops::new(tx.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        ops.jobs.adopt(&mut Vec::new(), 1, "send", "Sending", paths.len(), Arc::clone(&cancel));
        ops.jobs.rows[0].work = Some(unread(taildrop, &paths));
        let mount = as_server(dir.path());
        TURNS.set(Turns { silent: Some((at, dir.path().into())), ..Turns::default() });
        send_from(taildrop, paths.clone(), None, cancel, tx);
        assert_eq!(TURNS.take().seen, at + 1, "{case}: the send went on after the silence");
        drop(mount);
        settle(&mut ops, &rx);
        let job = &ops.jobs.rows[0];
        assert_eq!(job.reason, format!("{} is not responding.", dir.path().display()), "{case}");
        let known: Vec<_> = job.failed.iter().map(|(path, _)| path.to_string_lossy().into_owned()).collect();
        assert_eq!(known, if at < 6 { Vec::new() } else { paths.clone() }, "{case}: a part of the files was kept");
        retry_sends_all(&mut ops, &rx, &programs, &paths, &case);
    }
}

// Cancel during the size, the identity and the folder look; a test below holds the check of the selection.
#[test]
fn cancel_answers_at_every_look_before_the_program_starts() {
    let Some(programs) = stand_ins("cancel_answers_at_every_look_before_the_program_starts") else { return };
    for (taildrop, at) in [true, false].into_iter().flat_map(|taildrop| (0..3).map(move |at| (taildrop, at))) {
        let case = format!("taildrop: {taildrop}, look {at}");
        let dir = TestDir::new("send-cancel-look");
        let paths = vec![dir.file("a.txt", "abc").to_string_lossy().into_owned()];
        let (started_tx, started) = channel();
        let (_release, held) = channel();
        let (cancel, (tx, rx)) = (Arc::new(AtomicBool::new(false)), channel());
        let (job, root) = (Arc::clone(&cancel), dir.path().to_path_buf());
        std::thread::spawn(move || {
            let _mount = as_server(&root);
            TURNS.set(Turns { held: Some((at, started_tx, held)), ..Turns::default() });
            send_from(taildrop, paths, None, job, tx);
        });
        started.recv_timeout(LIMIT).expect("the send reached the look");
        cancel.store(true, Ordering::Relaxed);
        let (error, failed, line) = ending(&rx).expect("Cancel answered while the look was held");
        assert_eq!((error.as_str(), failed), (CANCELLED, Vec::new()), "{case}");
        assert!(!taildrop || line.contains(r#""cancelled":true"#), "{case}: {line}");
        assert!(!iomount::is_stuck(dir.path(), Duration::from_secs(60)), "{case}: a cancelled look marked its server");
        assert!(sent(&programs).is_empty(), "{case}: the program started");
    }
}

// Only a send whose identities were never read retries without them.
#[test]
fn a_retry_without_identities_stays_refused_once_they_were_read() {
    let paths = vec!["/nowhere/a".to_string()];
    for taildrop in [true, false] {
        let mut work = unread(taildrop, &paths);
        assert_eq!(work.retry(&[]), Ok(1));
        assert!(matches!(&work, Work::Send { selection: None, .. }) && work.paths() == paths);
    }
    let send = |selection, transport| Work::Send {
        peer: String::new(),
        name: String::new(),
        paths: paths.clone(),
        request: 9,
        selection,
        transport,
    };
    let refused = Err("No unchanged failed items can be retried.".to_string());
    assert_eq!(send(Some(Vec::new()), SendTransport::Taildrop).retry(&[]), refused);
    assert_eq!(send(Some(Vec::new()), SendTransport::LocalSend).retry(&[]), refused);
    assert_eq!(send(Some(Vec::new()), SendTransport::AirDrop).retry(&[]), refused);
    // A copy or a move is never repeated without identities.
    for moving in [false, true] {
        let (dest, policy) = ("/nowhere/b".into(), Policy::default());
        let mut work = Work::Transfer { moving, paths: paths.clone(), dest, selection: None, destination: None, policy };
        assert_eq!(work.retry(&[]), refused, "moving: {moving}");
    }
}

// Maps the sandbox onto an sshfs mount for looks taken on this thread.
fn as_server(dir: &Path) -> iomount::BodyGuard {
    iomount::test_hold_body(format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {} rw - fuse.sshfs s:/r rw\n",
        dir.display()
    ))
}

// One send from start to end on this thread. Without the stand-ins its address is refused before a program could start.
fn send_from(taildrop: bool, paths: Vec<String>, items: Option<Vec<Selected>>, cancel: Arc<AtomicBool>, tx: Sender<OpMsg>) {
    let (peer, address) = if std::env::var_os(STAND_INS).is_some() { ("nas", "192.0.2.7") } else { ("", "no address") };
    if taildrop {
        background(1, Send { peer: peer.into(), paths, request: 9, items }, cancel, tx);
    } else {
        localsend::background(1, address.into(), "Phone".into(), paths, 9, items, cancel, tx);
    }
}

fn ending(rx: &Receiver<OpMsg>) -> Option<(String, Vec<PathBuf>, String)> {
    loop {
        match rx.recv_timeout(Duration::from_secs(10)).ok()? {
            OpMsg::JobDone { error, failed, line, .. } => {
                return Some((error, failed.into_iter().map(|(path, _)| path).collect(), line))
            }
            _ => continue,
        }
    }
}

// A silent server ends either send with the sentence other jobs give, and the items it came with stay there to retry.
#[test]
fn a_silent_server_ends_either_send_with_not_responding() {
    for taildrop in [true, false] {
        let dir = TestDir::new("send-silent-server");
        let file = dir.file("a.txt", "abc");
        let paths = vec![file.to_string_lossy().into_owned()];
        let items = crate::backend::jobwork::capture(&paths);
        let _mount = as_server(dir.path());
        let _stuck = iomount::test_hold_stuck(dir.path().to_path_buf());
        let silent = format!("{} is not responding.", dir.path().display());
        let (tx, rx) = channel();
        send_from(taildrop, paths.clone(), Some(items), Arc::new(AtomicBool::new(false)), tx);
        let (error, failed, _) = ending(&rx).expect("the send ended");
        assert_eq!((error, failed), (silent.clone(), vec![file]), "taildrop: {taildrop}");
        let never = |_: &str, _: &[String]| panic!("the program was built");
        assert_eq!(drive(never, "nas", &paths, SEND_TIMEOUT, &AtomicBool::new(false)), Outcome::Failed(silent));
    }
}

// Each look is a call of its own, so 5 seconds of silence end a send and its total time never does.
#[test]
fn every_look_at_a_server_has_its_own_limit() {
    for taildrop in [true, false] {
        let dir = TestDir::new("send-look-each");
        let paths = three_files(&dir);
        let items: Vec<_> = paths.iter().map(|path| Selected::inspect(path).unwrap()).collect();
        // The last item was replaced since the menu, so the check looks at every file and refuses the send.
        std::fs::rename(dir.file("new", "new"), &paths[2]).unwrap();
        let _mount = as_server(dir.path());
        iomount::test_reset();
        let (tx, rx) = channel();
        send_from(taildrop, paths.clone(), Some(items), Arc::new(AtomicBool::new(false)), tx);
        let (error, _, _) = ending(&rx).expect("the send ended");
        assert_eq!(error, format!("{}: Selected item changed; reopen the menu.", paths[2]));
        assert_eq!(iomount::test_calls(), 2 * paths.len(), "one size and one check for each file");
    }
}

// The look is held on a channel, as a silent server holds it, and Cancel answers while it is still held.
#[test]
fn cancel_answers_while_a_look_at_a_server_is_held() {
    use crate::backend::menu_actions::remote::test_seams::HoldGuard;
    for taildrop in [true, false] {
        let dir = TestDir::new("send-held-look");
        let file = dir.file("a.txt", "abc");
        let paths = vec![file.to_string_lossy().into_owned()];
        let items = vec![Selected::inspect(&paths[0]).unwrap()];
        let (_hold, _hits, started, _release) = HoldGuard::install(file, Some(dir.path().to_path_buf()));
        let (cancel, (tx, rx)) = (Arc::new(AtomicBool::new(false)), channel());
        let (job, root) = (Arc::clone(&cancel), dir.path().to_path_buf());
        std::thread::spawn(move || {
            let _mount = as_server(&root);
            send_from(taildrop, paths, Some(items), job, tx);
        });
        started.recv_timeout(Duration::from_secs(10)).expect("the send looked at the file");
        cancel.store(true, Ordering::Relaxed);
        let (error, failed, line) = ending(&rx).expect("Cancel answered while the look was held");
        assert_eq!((error.as_str(), failed.len()), (CANCELLED, 0));
        assert!(!taildrop || line.contains(r#""cancelled":true"#), "{line}");
        assert!(!iomount::is_stuck(dir.path(), Duration::from_secs(60)), "a cancelled look marked its server");
    }
}
