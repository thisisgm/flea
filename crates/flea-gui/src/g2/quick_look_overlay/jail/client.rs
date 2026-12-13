//! The window's side of the preview worker: one worker per process, started on demand, every answer checked before use.
use super::answer::{receive, wait, Heard};
use super::fdpass;
use super::forkjail::READY;
use super::wire::{self, Mode};
use super::worker::FLAG;
use crate::g2::media_preview::sandbox::{inherit_none, jail};
use crate::g2::quick_look_overlay::RasterRefusal;
use gpui::RenderImage;
use std::collections::VecDeque;
use std::fs::File;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

// Where the sandbox mounts the worker binary.
const HELPER: &str = "/flea-preview";
// How long a starting worker has to say READY: bubblewrap, its exec and the Landlock probe.
const READY_WAIT: Duration = Duration::from_secs(10);
// Three worker deaths inside a minute stop the respawns for the session, and pictures show can't-show.
const DEATHS: usize = 3;
const DEATH_WINDOW: Duration = Duration::from_secs(60);
struct Worker {
    child: Child,
    requests: OwnedFd,
}

struct Client {
    executable: Option<PathBuf>,
    worker: Option<Worker>,
    deaths: VecDeque<Instant>,
    stopped: bool,
}

static CLIENT: Mutex<Client> = Mutex::new(Client {
    executable: None,
    worker: None,
    deaths: VecDeque::new(),
    stopped: false,
});

pub fn use_worker(executable: PathBuf) {
    if let Ok(mut client) = CLIENT.lock() {
        client.executable = Some(executable);
    }
}

pub fn warm() {
    let _ = std::thread::Builder::new()
        .name("flea-preview-start".into())
        .spawn(|| {
            if let Ok(mut client) = CLIENT.lock() {
                let _ = client.ready();
            }
        });
}

impl Client {
    // The running worker's request socket, starting one when there is none and the session still allows it.
    fn ready(&mut self) -> Option<&OwnedFd> {
        let alive = match self.worker.as_mut() {
            Some(worker) => matches!(worker.child.try_wait(), Ok(None)),
            None => false,
        };
        if !alive {
            if self.worker.take().is_some() {
                self.died();
            }
            if self.stopped {
                return None;
            }
            let executable = match &self.executable {
                Some(executable) => executable.clone(),
                None => std::env::current_exe().ok()?,
            };
            match start(executable) {
                Ok(worker) => self.worker = Some(worker),
                Err(reason) => {
                    eprintln!("flea-gui: the preview sandbox did not start: {reason}");
                    self.died();
                    return None;
                }
            }
        }
        self.worker.as_ref().map(|worker| &worker.requests)
    }

    fn died(&mut self) {
        let now = Instant::now();
        self.deaths.push_back(now);
        while self
            .deaths
            .front()
            .is_some_and(|at| now.duration_since(*at) > DEATH_WINDOW)
        {
            self.deaths.pop_front();
        }
        if self.deaths.len() >= DEATHS && !self.stopped {
            self.stopped = true;
            eprintln!("flea-gui: the preview sandbox failed {DEATHS} times in a minute; pictures are not decoded this session");
        }
    }
}

type Start = (PathBuf, mpsc::Sender<Result<Worker, String>>);

// bwrap's --die-with-parent fires when the starting thread ends, so every worker starts on one thread that lives as long as the window.
fn start(executable: PathBuf) -> Result<Worker, String> {
    static OWNER: OnceLock<Option<mpsc::Sender<Start>>> = OnceLock::new();
    let owner = OWNER.get_or_init(|| {
        let (asks, asked) = mpsc::channel::<Start>();
        std::thread::Builder::new()
            .name("flea-preview-owner".into())
            .spawn(move || {
                for (executable, answer) in asked {
                    let _ = answer.send(spawn(&executable));
                }
            })
            .ok()
            .map(|_| asks)
    });
    let (answer, answered) = mpsc::channel();
    owner
        .as_ref()
        .and_then(|asks| asks.send((executable, answer)).ok())
        .ok_or("the worker's owner thread did not start")?;
    answered
        .recv()
        .map_err(|_| "the worker's owner thread ended".to_string())?
}

fn spawn(executable: &Path) -> Result<Worker, String> {
    let (mine, theirs) = fdpass::pair().map_err(|error| error.to_string())?;
    let mut words = jail();
    words.extend(["--setenv", "MALLOC_ARENA_MAX", "2", "--ro-bind"].map(String::from));
    words.extend([executable.display().to_string(), HELPER.into()]);
    words.extend(["--", HELPER, FLAG].map(String::from));
    let mut command = Command::new("bwrap");
    command.args(words);
    // SAFETY: inherit_none makes only async-signal-safe calls, as a pre_exec hook must.
    unsafe {
        command.pre_exec(|| {
            inherit_none();
            Ok(())
        });
    }
    let mut child = command
        .stdin(Stdio::from(theirs))
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|error| format!("bwrap: {error}"))?;
    // The command keeps the parent's copy of the worker's socket end, and a bwrap that dies early reads as end of file only without it.
    drop(command);
    let heard = wait(&mine, READY_WAIT).and_then(|_| fdpass::recv(mine.as_raw_fd()).ok().flatten());
    match heard.as_ref().map(|message| message.payload.as_slice()) {
        Some([READY]) => Ok(Worker {
            child,
            requests: mine,
        }),
        other => {
            let _ = child.kill();
            let _ = child.wait();
            Err(format!("the worker answered {other:?} instead of READY"))
        }
    }
}

pub fn decode(
    path: &Path,
    target: (u32, u32),
    mode: Mode,
    current: &dyn Fn() -> bool,
) -> Result<Arc<RenderImage>, RasterRefusal> {
    if !current() {
        return Err(RasterRefusal::Unreadable);
    }
    super::rest::prune();
    // A row's exact text decodes to its own bytes, see docs/architecture/exact-names.md.
    let exact = path
        .to_str()
        .map_or(std::borrow::Cow::Borrowed(path), flea::bytename::text_path);
    let file = super::regfile::open_regular(&exact).ok_or(RasterRefusal::Unreadable)?;
    let key = answered(file.as_file(), target);
    // A final answer serves a Sharp request after its First, or a host-decoded repeat, as a copy so the two images stay apart.
    let from = match mode {
        Mode::First | Mode::Prefetch => None,
        Mode::Sharp => Some(Mode::First),
        Mode::Vector | Mode::CompressedVector | Mode::Heif | Mode::Picture => Some(mode),
    };
    // An animation whose lead the window still shows has the rest of its frames on the way, or already here.
    if let (Some(Mode::First), Some(key)) = (from, key) {
        if let Some(image) = super::rest::claim(key, current) {
            keep_final(key, Mode::First, &image);
            return Ok(image);
        }
    }
    if let (Some(from), Some(key)) = (from, key) {
        let reused = FINAL.lock().ok().and_then(|mut kept| {
            let at = kept
                .iter()
                .position(|(answered, _)| *answered == (key, from))?;
            kept.remove(at)?.1.upgrade()
        });
        if let Some(image) = reused.as_deref().and_then(wire::copy) {
            return Ok(image);
        }
    }
    if !current() {
        return Err(RasterRefusal::Unreadable);
    }
    let (mine, theirs) = fdpass::pair().map_err(|_| RasterRefusal::Unreadable)?;
    send(&wire::request(mode, target), file.as_file(), &theirs)?;
    // The worker's child now holds the only other copies, so its end closing reads as end of file here.
    drop(theirs);
    drop(file);
    let heard =
        receive(&mine, target, current, mode == Mode::First).map_err(|(refusal, why)| {
            if refusal != RasterRefusal::TooLarge && current() {
                eprintln!(
                    "flea-gui: Quick Look could not draw {}: {why}",
                    path.display()
                );
            }
            refusal
        })?;
    match heard {
        Heard::Whole(image, exact) => {
            if let (true, Some(key)) = (exact, key) {
                keep_final(key, mode, &image);
            }
            Ok(image)
        }
        // The socket stays open for the rest; without a key no Sharp request could find it, so it closes here.
        Heard::Lead(image) => {
            if let Some(key) = key {
                super::rest::follow(key, &image, mine, target);
            }
            Ok(image)
        }
    }
}

// Holds a final answer weakly for the request that would repeat its decode.
fn keep_final(key: Answered, mode: Mode, image: &Arc<RenderImage>) {
    if let Ok(mut kept) = FINAL.lock() {
        kept.retain(|(answered, image)| *answered != (key, mode) && image.strong_count() > 0);
        if kept.len() == KEPT_FINAL {
            kept.pop_front();
        }
        kept.push_back(((key, mode), Arc::downgrade(image)));
    }
}

// The file version and drawn size a final answer is for.
pub(super) type Answered = (
    crate::g2::quick_look_overlay::photo_source::Identity,
    (u32, u32),
);

// How many final answers wait for their repeat: a few, so pictures shown at once on different surfaces each keep theirs.
const KEPT_FINAL: usize = 4;

// A final answer with the mode that made it, held weakly so it lives only as long as the window shows it.
type Kept = ((Answered, Mode), Weak<RenderImage>);

static FINAL: Mutex<VecDeque<Kept>> = Mutex::new(VecDeque::new());

fn answered(file: &File, target: (u32, u32)) -> Option<Answered> {
    let meta = file.metadata().ok()?;
    Some((
        crate::g2::quick_look_overlay::photo_source::identity(&meta),
        target,
    ))
}

thread_local! {
    // Jobs this thread has handed the worker, which tests read to prove a reuse decoded nothing.
    static SENT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn sent_here() -> u64 {
    SENT.with(|sent| sent.get())
}

// Hands the job to the worker, starting a new one once when the running one has gone.
fn send(request: &[u8], file: &File, reply: &OwnedFd) -> Result<(), RasterRefusal> {
    let mut client = CLIENT.lock().map_err(|_| RasterRefusal::Unreadable)?;
    for _ in 0..2 {
        let requests = client.ready().ok_or(RasterRefusal::NoSandbox)?;
        let fds = [file.as_raw_fd(), reply.as_raw_fd(), reply.as_raw_fd()];
        if fdpass::send(requests.as_raw_fd(), request, &fds).is_ok() {
            SENT.with(|sent| sent.set(sent.get() + 1));
            return Ok(());
        }
        if let Some(mut worker) = client.worker.take() {
            let _ = worker.child.kill();
            let _ = worker.child.wait();
            client.died();
        }
    }
    Err(RasterRefusal::NoSandbox)
}
