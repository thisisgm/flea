use super::*;
use crate::presentation::{fixture::Fixture, wake::receive};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
};
use zbus::{connection::Builder, object_server::SignalEmitter};

fn owned(value: impl Into<Value<'static>>) -> OwnedValue {
    OwnedValue::try_from(value.into()).unwrap()
}

#[test]
fn accent_accepts_tuple_and_array_and_rejects_invalid_channels() {
    let tuple = owned((200.0_f64 / 255.0, 136.0_f64 / 255.0, 0.0_f64));
    let array = owned(vec![200.0_f64 / 255.0, 136.0_f64 / 255.0, 0.0_f64]);
    assert_eq!(accent(&tuple), Some([200, 136, 0]));
    assert_eq!(accent(&array), accent(&tuple));
    for invalid in [
        owned((f64::NAN, 0.0, 0.0)),
        owned((f64::INFINITY, 0.0, 0.0)),
        owned((-0.1_f64, 0.0, 0.0)),
        owned((1.1_f64, 0.0, 0.0)),
        owned(vec![1.0_f64, 0.0]),
        owned((1_u32, 0_u32, 0_u32)),
    ] {
        assert_eq!(accent(&invalid), None);
    }
    let settings = HashMap::from([
        ("accent-color".into(), array),
        ("color-scheme".into(), owned(3_u32)),
        ("contrast".into(), owned("1")),
    ]);
    assert_eq!(
        parse(&settings),
        PortalAppearance {
            accent: Some([200, 136, 0]),
            ..PortalAppearance::default()
        }
    );
}

struct Bus(Child);

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Bus {
    fn new() -> (Self, String) {
        let child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--nopidfile", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon for the private portal fixture");
        let mut bus = Self(child);
        let mut address = String::new();
        BufReader::new(bus.0.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        (bus, address.trim().to_owned())
    }
}

struct Mock {
    scheme: Arc<AtomicU32>,
    reads: Arc<AtomicU32>,
}

#[zbus::interface(name = "org.freedesktop.portal.Settings")]
impl Mock {
    fn read_all(&self, namespaces: Vec<String>) -> HashMap<String, Settings> {
        assert_eq!(namespaces, [APPEARANCE]);
        self.reads.fetch_add(1, Ordering::Relaxed);
        if self.scheme.load(Ordering::Relaxed) == u32::MAX {
            return HashMap::new();
        }
        HashMap::from([(
            APPEARANCE.into(),
            HashMap::from([
                (
                    "color-scheme".into(),
                    owned(self.scheme.load(Ordering::Relaxed)),
                ),
                (
                    "accent-color".into(),
                    owned((200.0_f64 / 255.0, 136.0_f64 / 255.0, 0.0_f64)),
                ),
                ("contrast".into(), owned(1_u32)),
            ]),
        )])
    }

    #[zbus(signal)]
    async fn setting_changed(
        emitter: &SignalEmitter<'_>,
        namespace: &str,
        key: &str,
        value: Value<'_>,
    ) -> zbus::Result<()>;
}

fn provider(address: &str, scheme: Arc<AtomicU32>, reads: Arc<AtomicU32>) -> Connection {
    future::block_on(
        Builder::address(address)
            .unwrap()
            .name(DESTINATION)
            .unwrap()
            .serve_at(PATH, Mock { scheme, reads })
            .unwrap()
            .build(),
    )
    .unwrap()
}

#[test]
fn private_portal_reads_authoritative_values_once_per_burst_and_caches_them() {
    let (_bus, address) = Bus::new();
    let scheme = Arc::new(AtomicU32::new(2));
    let reads = Arc::new(AtomicU32::new(0));
    let provider = provider(&address, scheme.clone(), reads.clone());
    let fixture = Fixture::new("portal-cache");
    let cache = fixture.path().join(flea::desktop_theme::PORTAL_CACHE);
    let (sender, signals) = async_channel::unbounded();
    let connect = move || {
        let address = address.clone();
        async move { Builder::address(address.as_str())?.build().await }
    };
    let (worker, _answer) =
        start_with(cache.clone(), None, sender, connect.clone(), RETRY_INITIAL).unwrap();
    let update = || match receive(&signals, Instant::now() + Duration::from_secs(3)).unwrap() {
        Some(Signal::Portal(next)) => next,
        _ => panic!("expected portal state"),
    };
    let first = update();
    assert_eq!(
        first,
        PortalAppearance {
            scheme: 2,
            accent: Some([200, 136, 0]),
            contrast: 1
        }
    );
    assert_eq!(cached(&cache), Some(first));
    let emitter = SignalEmitter::new(&provider, PATH).unwrap();
    scheme.store(1, Ordering::Relaxed);
    future::block_on(async {
        Mock::setting_changed(
            &emitter,
            "org.freedesktop.unrelated",
            "contrast",
            0_u32.into(),
        )
        .await
        .unwrap();
    });
    assert!(matches!(
        receive(&signals, Instant::now() + SETTLE * 3),
        Ok(None)
    ));
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    future::block_on(async {
        // Old COSMIC sent ad; duplicate/stale payloads are never the source of truth.
        for _ in 0..3 {
            Mock::setting_changed(
                &emitter,
                APPEARANCE,
                "accent-color",
                vec![1.0_f64, 0.0, 1.0].into(),
            )
            .await
            .unwrap();
        }
    });
    let next = PortalAppearance { scheme: 1, ..first };
    assert_eq!(update(), next);
    assert_eq!(cached(&cache), Some(next));
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    assert!(matches!(
        receive(&signals, Instant::now() + SETTLE * 3),
        Ok(None)
    ));
    assert_eq!(reads.load(Ordering::Relaxed), 2);

    scheme.store(u32::MAX, Ordering::Relaxed);
    future::block_on(Mock::setting_changed(
        &emitter,
        APPEARANCE,
        "color-scheme",
        0_u32.into(),
    ))
    .unwrap();
    assert_eq!(update(), PortalAppearance::default());
    assert_eq!(cached(&cache), Some(PortalAppearance::default()));
    drop(worker);
    assert!(receive(&signals, Instant::now() + Duration::from_secs(3)).is_err());
    cache_file::store(&cache, &next.cache_text()).unwrap();
    let (sender, signals) = async_channel::unbounded();
    let (_worker, answer) =
        start_with(cache.clone(), Some(next), sender, connect, RETRY_INITIAL).unwrap();
    let default = PortalAppearance::default();
    assert_eq!(
        answer.reply.recv_timeout(Duration::from_secs(3)).unwrap(),
        default
    );
    assert!(matches!(
        receive(&signals, Instant::now() + Duration::from_secs(3)),
        Ok(Some(Signal::Portal(value))) if value == default
    ));
    assert_eq!(cached(&cache), Some(default));
    fixture.cleanup();
}

#[test]
fn a_slow_initial_portal_read_is_bounded_and_cancellable() {
    let fixture = Fixture::new("slow-portal");
    let (sender, signals) = async_channel::unbounded();
    let (worker, answer) = start_with(
        fixture.path().join("never"),
        None,
        sender,
        future::pending,
        RETRY_INITIAL,
    )
    .unwrap();
    assert_eq!(answer.wait(), None);
    drop(worker);
    assert!(receive(&signals, Instant::now() + Duration::from_secs(3)).is_err());
    fixture.cleanup();
}

#[test]
fn portal_retries_a_failed_connection_and_preserves_cached_appearance() {
    let (_bus, address) = Bus::new();
    let scheme = Arc::new(AtomicU32::new(2));
    let provider = provider(&address, scheme.clone(), Arc::new(AtomicU32::new(0)));
    let fixture = Fixture::new("portal-reconnect");
    let cache = fixture.path().join(flea::desktop_theme::PORTAL_CACHE);
    let previous = PortalAppearance {
        scheme: 1,
        ..PortalAppearance::default()
    };
    cache_file::store(&cache, &previous.cache_text()).unwrap();

    let (sender, signals) = async_channel::unbounded();
    let (allow, allowed) = async_channel::bounded(1);
    let mut first = true;
    let connect = move || {
        let fail = std::mem::take(&mut first);
        let address = address.clone();
        let allowed = allowed.clone();
        async move {
            if fail {
                return Err(zbus::Error::Failure("first connection failed".into()));
            }
            allowed.recv().await.unwrap();
            Builder::address(address.as_str())?.build().await
        }
    };
    let (worker, answer) = start_with(
        cache.clone(),
        Some(previous),
        sender,
        connect,
        Duration::from_millis(1),
    )
    .unwrap();
    let guard = Duration::from_secs(3);
    assert!(matches!(
        answer.reply.recv_timeout(guard),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    assert_eq!(cached(&cache), Some(previous));
    assert!(signals.is_empty());

    let _ = allow.try_send(());
    let update = || match receive(&signals, Instant::now() + guard) {
        Ok(Some(Signal::Portal(next))) => next,
        _ => panic!("expected portal update after retry"),
    };
    let next = update();
    assert_eq!(next.scheme, 2);
    assert_eq!(cached(&cache), Some(next));

    scheme.store(1, Ordering::Relaxed);
    let emitter = SignalEmitter::new(&provider, PATH).unwrap();
    future::block_on(Mock::setting_changed(
        &emitter,
        APPEARANCE,
        "color-scheme",
        1_u32.into(),
    ))
    .unwrap();
    assert_eq!(update(), PortalAppearance { scheme: 1, ..next });
    drop(worker);
    fixture.cleanup();
}

#[test]
fn portal_stops_during_retry_when_the_update_receiver_closes() {
    let (sender, signals) = async_channel::unbounded();
    let (running, stopped) = mpsc::channel::<()>();
    let (_worker, answer) = start_with(
        PathBuf::new(),
        None,
        sender,
        move || {
            let _ = &running;
            future::ready(Err(zbus::Error::Failure("connection failed".into())))
        },
        RETRY_MAX,
    )
    .unwrap();
    let guard = Duration::from_secs(3);
    assert!(matches!(
        answer.reply.recv_timeout(guard),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    drop(signals);
    assert!(matches!(
        stopped.recv_timeout(guard),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn a_missing_session_bus_ends_the_retries() {
    let (sender, signals) = async_channel::unbounded();
    let attempts = Arc::new(AtomicU32::new(0));
    let counted = attempts.clone();
    let (_worker, _answer) = start_with(
        PathBuf::new(),
        None,
        sender,
        move || {
            counted.fetch_add(1, Ordering::Relaxed);
            future::ready(Err(zbus::Error::Failure("no session bus".into())))
        },
        Duration::from_millis(1),
    )
    .unwrap();
    // The worker holds the only sender, so the closed channel proves its thread ended.
    assert!(receive(&signals, Instant::now() + Duration::from_secs(3)).is_err());
    assert_eq!(attempts.load(Ordering::Relaxed), CONNECT_ATTEMPTS);
}

#[test]
fn a_portal_that_starts_late_or_restarts_is_read_on_one_connection() {
    let (_bus, address) = Bus::new();
    let fixture = Fixture::new("portal-owner");
    let (sender, signals) = async_channel::unbounded();
    let connections = Arc::new(AtomicU32::new(0));
    let (counted, bus) = (connections.clone(), address.clone());
    let connect = move || {
        counted.fetch_add(1, Ordering::Relaxed);
        let bus = bus.clone();
        async move { Builder::address(bus.as_str())?.build().await }
    };
    let cache = fixture.path().join(flea::desktop_theme::PORTAL_CACHE);
    let (worker, answer) =
        start_with(cache, None, sender, connect, Duration::from_millis(1)).unwrap();
    let guard = Duration::from_secs(3);
    // The first read over, with nobody on the bus to answer it.
    assert_eq!(
        answer.reply.recv_timeout(guard),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    for scheme in [2, 1] {
        let reads = Arc::new(AtomicU32::new(0));
        let portal = provider(&address, Arc::new(AtomicU32::new(scheme)), reads.clone());
        match receive(&signals, Instant::now() + guard) {
            Ok(Some(Signal::Portal(next))) => assert_eq!(next.scheme, scheme),
            _ => panic!("the portal's start asks for a read"),
        }
        assert_eq!(reads.load(Ordering::Relaxed), 1);
        future::block_on(portal.close()).unwrap();
    }
    assert_eq!(
        connections.load(Ordering::Relaxed),
        1,
        "no polling reconnect"
    );
    drop(worker);
    fixture.cleanup();
}

#[path = "portal_retry_tests.rs"]
mod retry;
