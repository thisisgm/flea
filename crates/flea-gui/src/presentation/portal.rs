//! Desktop appearance via XDG Settings. All D-Bus I/O stays off the UI thread.

use super::{cache_file, diagnostics::Diagnostics, wake::Signal};
use async_io::Timer;
use flea::desktop_theme::{PortalAppearance, CHANNEL_MAX, CONTRAST_HIGH, SCHEME_LIGHT};
use futures_lite::{future, Stream, StreamExt};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use zbus::{
    proxy::{OwnerChangedStream, SignalStream},
    zvariant::{OwnedValue, Value},
    Connection, Proxy,
};

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";
const CACHE_BYTES: u64 = 1024;
const LAUNCH: Duration = Duration::from_millis(40);
const SETTLE: Duration = Duration::from_millis(30);
const RETRY_INITIAL: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(30);
// A desktop with no session bus gives up here, about half a minute in; the cached appearance stands.
const CONNECT_ATTEMPTS: u32 = 6;

type Settings = HashMap<String, OwnedValue>;

pub(super) fn cached(path: &Path) -> Option<PortalAppearance> {
    let text = flea::backend::regfile::read_text(path, CACHE_BYTES).ok()?;
    PortalAppearance::from_cache(&text)
}

pub(super) struct Worker {
    _stop: async_channel::Sender<()>,
}

pub(super) struct Initial {
    reply: mpsc::Receiver<PortalAppearance>,
    deadline: Instant,
}

impl Initial {
    pub(super) fn wait(self) -> Option<PortalAppearance> {
        self.reply
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            .ok()
    }
}

struct Cache {
    path: PathBuf,
    diagnostics: Diagnostics,
}

#[cfg(test)]
impl From<PathBuf> for Cache {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            diagnostics: Diagnostics::default(),
        }
    }
}

pub(super) fn start(
    path: PathBuf,
    previous: Option<PortalAppearance>,
    sender: async_channel::Sender<Signal>,
    diagnostics: Diagnostics,
) -> io::Result<(Worker, Initial)> {
    start_with(
        Cache { path, diagnostics },
        previous,
        sender,
        Connection::session,
        RETRY_INITIAL,
    )
}

fn start_with<Fut>(
    cache: impl Into<Cache>,
    previous: Option<PortalAppearance>,
    sender: async_channel::Sender<Signal>,
    connect: impl FnMut() -> Fut + Send + 'static,
    retry_initial: Duration,
) -> io::Result<(Worker, Initial)>
where
    Fut: Future<Output = zbus::Result<Connection>> + Send + 'static,
{
    start_with_timer(
        cache,
        previous,
        sender,
        connect,
        retry_initial,
        Timer::after,
    )
}

fn start_with_timer<Fut, Pause>(
    cache: impl Into<Cache>,
    mut previous: Option<PortalAppearance>,
    sender: async_channel::Sender<Signal>,
    mut connect: impl FnMut() -> Fut + Send + 'static,
    retry_initial: Duration,
    pause: impl FnMut(Duration) -> Pause + Send + 'static,
) -> io::Result<(Worker, Initial)>
where
    Fut: Future<Output = zbus::Result<Connection>> + Send + 'static,
    Pause: Future,
{
    let cache = cache.into();
    let (stop, stopping) = async_channel::bounded(1);
    let (answer, reply) = mpsc::channel();
    let deadline = Instant::now() + LAUNCH;
    thread::Builder::new()
        .name("flea-portal-appearance".into())
        .spawn(move || {
            let cancelled = future::or(
                async {
                    let _ = stopping.recv().await;
                },
                sender.closed(),
            );
            future::block_on(future::or(cancelled, async {
                let mut answer = Some(answer);
                let mut retry = Retry {
                    initial: retry_initial,
                    next: retry_initial,
                    pause,
                };
                let mut failures = 0;
                while failures < CONNECT_ATTEMPTS {
                    if failures > 0 {
                        retry.wait().await;
                    }
                    let first_answer = answer.take();
                    match subscribe(connect()).await {
                        Ok((proxy, changes)) => {
                            watch(
                                &cache,
                                &mut previous,
                                &sender,
                                first_answer,
                                &proxy,
                                changes,
                                &mut retry,
                            )
                            .await;
                            // The bus itself went away, which counts as the first failure of a new run.
                            failures = 1;
                        }
                        Err(error) => {
                            drop(first_answer);
                            log::debug!("portal appearance: {error}");
                            failures += 1;
                        }
                    }
                }
            }));
        })?;
    Ok((Worker { _stop: stop }, Initial { reply, deadline }))
}

/// What asks for another read: a changed setting, or the portal starting or restarting on the bus.
struct Changes {
    settings: SignalStream<'static>,
    owner: OwnerChangedStream<'static>,
}

impl Changes {
    // False once the bus connection is gone. An absent portal only waits here, with no timer.
    async fn next(&mut self) -> bool {
        let Self { settings, owner } = self;
        future::or(async { settings.next().await.is_some() }, async {
            loop {
                match owner.next().await {
                    Some(Some(_)) => return true,
                    Some(None) => {}
                    None => return false,
                }
            }
        })
        .await
    }
}

async fn subscribe(
    connect: impl Future<Output = zbus::Result<Connection>>,
) -> zbus::Result<(Proxy<'static>, Changes)> {
    let proxy = Proxy::new_owned(connect.await?, DESTINATION, PATH, INTERFACE).await?;
    // Subscribe before the first read so a racing settings change or portal start gets another read.
    let owner = proxy.receive_owner_changed().await?;
    let settings = proxy
        .receive_signal_with_args("SettingChanged", &[(0, APPEARANCE)])
        .await?;
    Ok((proxy, Changes { settings, owner }))
}

struct Retry<F> {
    initial: Duration,
    next: Duration,
    pause: F,
}

impl<F, Pause> Retry<F>
where
    F: FnMut(Duration) -> Pause,
    Pause: Future,
{
    async fn wait(&mut self) {
        (self.pause)(self.next).await;
        self.next = (self.next * 2).min(RETRY_MAX);
    }

    fn reset(&mut self) {
        self.next = self.initial;
    }
}

async fn watch<Pause: Future>(
    cache: &Cache,
    previous: &mut Option<PortalAppearance>,
    sender: &async_channel::Sender<Signal>,
    answer: Option<mpsc::Sender<PortalAppearance>>,
    proxy: &Proxy<'_>,
    mut changes: Changes,
    retry: &mut Retry<impl FnMut(Duration) -> Pause>,
) {
    let mut read_errors = HashSet::new();
    let first = read_appearance(proxy, &mut read_errors).await;
    let mut healthy = first.is_some();
    if let Some(next) = first {
        retry.reset();
        if let Some(answer) = &answer {
            let _ = answer.send(next);
        }
        if !publish(cache, previous, sender, next) {
            return;
        }
    }
    drop(answer);
    while changes.next().await && settled(&mut changes.settings).await {
        // The bus can stay up while ReadAll repeatedly activates a crashing service.
        if !healthy {
            retry.wait().await;
        }
        let next = read_appearance(proxy, &mut read_errors).await;
        healthy = next.is_some();
        if let Some(next) = next {
            retry.reset();
            if !publish(cache, previous, sender, next) {
                return;
            }
        }
    }
}

async fn settled<S: Stream + Unpin>(signals: &mut S) -> bool {
    let until = Instant::now() + SETTLE;
    future::or(
        async {
            Timer::at(until).await;
            true
        },
        async {
            while signals.next().await.is_some() {
                if Instant::now() >= until {
                    return true;
                }
            }
            false
        },
    )
    .await
}

async fn read_appearance(
    proxy: &Proxy<'_>,
    read_errors: &mut HashSet<String>,
) -> Option<PortalAppearance> {
    let result: zbus::Result<HashMap<String, Settings>> =
        proxy.call("ReadAll", &(&[APPEARANCE][..],)).await;
    match result {
        Ok(settings) => Some(
            settings
                .get(APPEARANCE)
                .map_or_else(PortalAppearance::default, parse),
        ),
        Err(error) => {
            if read_errors.insert(error.to_string()) {
                log::debug!("portal appearance ReadAll: {error}");
            }
            None
        }
    }
}

// Sample input: {"color-scheme": <uint32 1>, "accent-color": <(0.21, 0.52, 0.89)>, "contrast": <uint32 0>}
fn parse(settings: &Settings) -> PortalAppearance {
    let number = |key, max| {
        settings
            .get(key)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|&value| value <= max)
            .unwrap_or_default()
    };
    PortalAppearance {
        scheme: number("color-scheme", SCHEME_LIGHT),
        contrast: number("contrast", CONTRAST_HIGH),
        accent: settings.get("accent-color").and_then(accent),
    }
}

// Sample input: (0.21, 0.52, 0.89) or [0.21, 0.52, 0.89] from older COSMIC.
fn accent(value: &OwnedValue) -> Option<[u8; 3]> {
    let channels = match &**value {
        Value::Structure(value) => value.fields(),
        Value::Array(value) => value.inner(),
        _ => return None,
    };
    let [Value::F64(r), Value::F64(g), Value::F64(b)] = channels else {
        return None;
    };
    let rgb = [*r, *g, *b];
    rgb.iter()
        .all(|v| (0.0..=1.0).contains(v))
        .then(|| rgb.map(|v| (v * CHANNEL_MAX).round() as u8))
}

fn publish(
    cache: &Cache,
    previous: &mut Option<PortalAppearance>,
    sender: &async_channel::Sender<Signal>,
    next: PortalAppearance,
) -> bool {
    if *previous == Some(next) {
        return true;
    }
    *previous = Some(next);
    if let Err(error) = cache_file::store(&cache.path, &next.cache_text()) {
        cache.diagnostics.report(format_args!(
            "flea-gui: portal cache {}: {error}",
            cache.path.display()
        ));
    }
    sender.try_send(Signal::Portal(next)).is_ok()
}

#[cfg(test)]
#[path = "portal_tests.rs"]
mod tests;
