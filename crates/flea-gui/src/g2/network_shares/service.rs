//! Runs GIO and bridge checks off the UI thread, with one timer and generation-checked replies.
use super::mount::{Effect, Mounts, Request};
use crate::g2::device_rail::process::{Event, Job, Runner, Slot};
use flea::ui_logic_device_rail::Note;
use flea::ui_logic_network_shares::bridge::{self, Action, Bridge};
use gpui::{Context, EventEmitter, Task};
use std::{rc::Rc, time::Duration};

#[path = "service_release.rs"]
mod release;

pub struct ServiceEvent(pub Effect);
struct Wait {
    generation: u64,
    path: String,
    label: String,
    origin: u64,
    flow: Bridge,
}
pub struct Service {
    pub result: super::result::ResultState,
    pub mounts: Mounts,
    pub(super) runner: Rc<dyn Runner>,
    child: Slot,
    child_generation: Option<u64>,
    release: Slot,
    releasing: Option<release::Releasing>,
    check: Slot,
    pub(super) store: Slot,
    pub(super) store_epoch: u64,
    check_busy: bool,
    bridge: Option<Wait>,
    pub(super) readers: Vec<Task<()>>,
    timer: Option<Task<()>>,
    epoch: Option<std::time::Instant>,
    pub runtime_dir: String,
    pub fuse_binary: String,
}
impl EventEmitter<ServiceEvent> for Service {}
impl Service {
    pub fn new(runner: Rc<dyn Runner>, runtime_dir: String, fuse_binary: String) -> Self {
        Self {
            result: Default::default(),
            mounts: Mounts {
                auth_binary: std::env::var_os("FLEA_GIO_AUTH").unwrap_or_default(),
                ..Mounts::default()
            },
            runner,
            child: Slot::default(),
            child_generation: None,
            release: Slot::default(),
            releasing: None,
            check: Slot::default(),
            store: Slot::default(),
            store_epoch: 0,
            check_busy: false,
            bridge: None,
            readers: Vec::new(),
            timer: None,
            epoch: None,
            runtime_dir,
            fuse_binary,
        }
    }
    pub fn now(&mut self, cx: &gpui::App) -> u64 {
        let now = cx.background_executor().now();
        let epoch = *self.epoch.get_or_insert(now);
        now.saturating_duration_since(epoch).as_millis() as u64
    }
    pub fn shutdown(&mut self, cx: &mut Context<Self>) -> Task<()> {
        self.timer = None;
        self.bridge = None;
        self.mounts.stop_all();
        self.child.kill();
        self.child_generation = None;
        self.release.kill();
        self.releasing = None;
        self.check.kill();
        self.store.kill();
        self.store_epoch = self.store_epoch.wrapping_add(1);
        self.check_busy = false;
        let readers = std::mem::take(&mut self.readers);
        cx.spawn(async move |_, _| {
            for reader in readers {
                reader.await;
            }
        })
    }
    pub fn open_share(&mut self, request: Request, now: u64, cx: &mut Context<Self>) {
        self.open_verified(request, Vec::new(), now, cx);
    }
    pub fn open_verified(
        &mut self,
        request: Request,
        identities: Vec<String>,
        now: u64,
        cx: &mut Context<Self>,
    ) {
        let _ = self.now(cx);
        let effects = self.mounts.open_verified(request, identities, now);
        self.apply(effects, now, cx);
    }
    pub fn cancel(&mut self, id: u64, now: u64, cx: &mut Context<Self>) {
        let effects = self.mounts.cancel(id);
        if !effects.is_empty() {
            self.result = super::result::ResultState::Cancelled;
        }
        self.apply(effects, now, cx);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn peeked(
        &mut self,
        generation: u64,
        path: &str,
        names: &[String],
        failed: bool,
        login: &str,
        now: u64,
        cx: &mut Context<Self>,
    ) {
        let effects = self
            .mounts
            .peeked(generation, path, names, failed, login, now);
        self.apply(effects, now, cx);
    }
    pub(super) fn apply(&mut self, effects: Vec<Effect>, now: u64, cx: &mut Context<Self>) {
        for effect in effects {
            if let Some(result) = super::result::ResultState::effect(&effect) {
                self.result = result;
            }
            match effect {
                Effect::Run {
                    generation,
                    phase,
                    job,
                } => {
                    let handle = self.runner.start(job);
                    self.child_generation = Some(generation);
                    let events = handle.events.clone();
                    let run = self.child.start(handle);
                    self.readers.retain(|task| !task.is_ready());
                    self.readers.push(cx.spawn(async move |this, cx| {
                        while let Ok(event) = events.recv().await {
                            if let Event::Exited(out) = event {
                                let _ = this.update(cx, |this, cx| {
                                    if this.child.ended(run) {
                                        this.child_generation = None;
                                        let now = this.now(cx);
                                        let mut effects =
                                            this.mounts.exited(generation, phase, &out, now);
                                        // NetworkMounts.qml infoProcess.onExited: every Open follows this exit, so this is the one re-list a mount gets.
                                        if phase == super::mount::Phase::Info {
                                            effects.insert(0, Effect::RefreshMounts);
                                        }
                                        this.apply(effects, now, cx);
                                    }
                                });
                                break;
                            }
                        }
                    }));
                }
                Effect::Kill(generation) => {
                    if self.child_generation == Some(generation) {
                        self.child.kill();
                        self.child_generation = None;
                    }
                    if self
                        .bridge
                        .as_ref()
                        .is_some_and(|b| b.generation == generation)
                    {
                        let origin = self.bridge.take().map_or(0, |b| b.origin);
                        self.check.kill();
                        self.check_busy = false;
                        cx.emit(ServiceEvent(Effect::Settled { origin }));
                    }
                }
                Effect::EnsureBridge {
                    generation,
                    path,
                    label,
                    origin,
                } => {
                    let dir = bridge::bridge_dir(&self.runtime_dir);
                    if !bridge::needs_bridge(&path, &dir) {
                        let effects = self.mounts.bridge_ready(generation, &path, now);
                        self.apply(effects, now, cx);
                        continue;
                    }
                    if let Some(wait) = &self.bridge {
                        // Only the pane already waiting for this folder needs no word: that wait opens it.
                        let served = wait.path == path && wait.origin == origin;
                        let note = Note::new("network.another_opening", &[]);
                        let mut effects = self.mounts.bridge_failed(generation, &note);
                        if !served {
                            effects.push(Effect::Say { note, origin });
                        }
                        self.apply(effects, now, cx);
                        continue;
                    }
                    let mut flow = Bridge::default();
                    let first = flow.ensure(now);
                    let label = bridge::display_name(&label, &path);
                    self.bridge = Some(Wait {
                        generation,
                        path,
                        label,
                        origin,
                        flow,
                    });
                    self.bridge_actions(vec![first], now, cx);
                }
                Effect::Store { job, origin } => self.store(job, origin, cx),
                other => cx.emit(ServiceEvent(other)),
            }
        }
        self.arm(now, cx);
    }
    fn bridge_actions(&mut self, actions: Vec<Action>, now: u64, cx: &mut Context<Self>) {
        for action in actions {
            let Some(wait) = self.bridge.as_ref() else {
                continue;
            };
            let (generation, path, label, origin) = (
                wait.generation,
                wait.path.clone(),
                wait.label.clone(),
                wait.origin,
            );
            match action {
                Action::CheckDirectory | Action::Classify | Action::CheckFile | Action::Poll => {
                    if self.check_busy {
                        continue;
                    }
                    self.check_busy = true;
                    let flag = if action == Action::CheckFile || action == Action::Poll {
                        "-e"
                    } else {
                        "-d"
                    };
                    let job = Job::plain(&["test", flag, &path]);
                    let handle = self.runner.start(job);
                    let events = handle.events.clone();
                    let run = self.check.start(handle);
                    self.readers.retain(|task| !task.is_ready());
                    self.readers.push(cx.spawn(async move |this, cx| {
                        while let Ok(event) = events.recv().await {
                            if let Event::Exited(out) = event {
                                let _ = this.update(cx, |this, cx| {
                                    if !this.check.ended(run) {
                                        return;
                                    }
                                    this.check_busy = false;
                                    let now = this.now(cx);
                                    if let Some(wait) =
                                        this.bridge.as_mut().filter(|b| b.generation == generation)
                                    {
                                        let next = wait.flow.checked(out.code == 0, now);
                                        this.bridge_actions(next.into_iter().collect(), now, cx);
                                        this.arm(now, cx);
                                    }
                                });
                                break;
                            }
                        }
                    }));
                }
                Action::Start => {
                    let binary = self.fuse_binary.clone();
                    let dir = bridge::bridge_dir(&self.runtime_dir);
                    let _ = std::thread::Builder::new()
                        .name("flea-gvfs-daemon".into())
                        .spawn(move || {
                            #[cfg(unix)]
                            use std::os::unix::process::CommandExt;
                            use std::process::{Command, Stdio};
                            let argv = bridge::fuse_argv(&binary, &dir);
                            let mut command = Command::new(&argv[0]);
                            command
                                .args(&argv[1..])
                                .stdin(Stdio::null())
                                .stdout(Stdio::null())
                                .stderr(Stdio::null());
                            #[cfg(unix)]
                            command.process_group(0);
                            if let Ok(mut child) = command.spawn() {
                                let _ = child.wait();
                            }
                        });
                }

                Action::Ready(is_dir) => {
                    self.bridge = None;
                    self.check.kill();
                    self.check_busy = false;
                    cx.emit(ServiceEvent(Effect::Settled { origin }));
                    let effects = self
                        .mounts
                        .bridge_ready(generation, &path, now)
                        .into_iter()
                        .map(|e| match e {
                            Effect::Open {
                                path,
                                uri,
                                label,
                                origin,
                            } if !is_dir => Effect::OpenFile {
                                path,
                                uri,
                                label,
                                origin,
                            },
                            other => other,
                        })
                        .collect();
                    self.apply(effects, now, cx);
                }
                Action::Show => cx.emit(ServiceEvent(Effect::Starting {
                    note: Note::new("network.bridge_starting", &[&label]),
                    origin,
                })),
                Action::Failed => {
                    self.bridge = None;
                    self.check.kill();
                    self.check_busy = false;
                    let note = Note::new("network.bridge_failed_timeout", &[&label]);
                    let mut effects = self.mounts.bridge_failed(generation, &note);
                    effects.push(Effect::Settled { origin });
                    effects.push(Effect::Say { note, origin });
                    self.apply(effects, now, cx);
                }
                Action::Busy => cx.emit(ServiceEvent(Effect::Say {
                    note: Note::new("network.another_opening", &[]),
                    origin,
                })),
            }
        }
    }
    fn arm(&mut self, now: u64, cx: &mut Context<Self>) {
        let due = [
            self.mounts.deadline(),
            self.bridge.as_ref().and_then(|b| b.flow.deadline()),
            self.releasing.as_ref().map(|r| r.due),
        ]
        .into_iter()
        .flatten()
        .min();
        let Some(due) = due else {
            self.timer = None;
            return;
        };
        self.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(due.saturating_sub(now)))
                .await;
            let _ = this.update(cx, |this, cx| {
                let now = this.now(cx);
                let actions = this
                    .bridge
                    .as_mut()
                    .map(|b| b.flow.tick(now))
                    .unwrap_or_default();
                this.bridge_actions(actions, now, cx);
                this.release_expired(now, cx);
                let effects = this.mounts.tick(now);
                this.apply(effects, now, cx);
            });
        }));
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.child.kill();
        self.release.kill();
        self.check.kill();
        self.store.kill();
    }
}
