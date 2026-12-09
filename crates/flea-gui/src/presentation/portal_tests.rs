use super::*;
use crate::presentation::fixture::Fixture;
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

#[test]
fn private_portal_reads_authoritative_values_once_per_burst_and_caches_them() {
    let (_bus, address) = Bus::new();
    let scheme = Arc::new(AtomicU32::new(2));
    let reads = Arc::new(AtomicU32::new(0));
    let provider = future::block_on(
        Builder::address(address.as_str())
            .unwrap()
            .name(DESTINATION)
            .unwrap()
            .serve_at(
                PATH,
                Mock {
                    scheme: scheme.clone(),
                    reads: reads.clone(),
                },
            )
            .unwrap()
            .build(),
    )
    .unwrap();
    let fixture = Fixture::new("portal-cache");
    let cache = fixture.path().join(flea::desktop_theme::PORTAL_CACHE);
    let (sender, signals) = mpsc::channel();
    let connect = || {
        let address = address.clone();
        async move { Builder::address(address.as_str())?.build().await }
    };
    let (worker, _answer) = start_with(cache.clone(), None, sender, connect()).unwrap();
    let update = || match signals.recv_timeout(Duration::from_secs(3)).unwrap() {
        Signal::Portal(next) => next,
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
        signals.recv_timeout(SETTLE * 3),
        Err(mpsc::RecvTimeoutError::Timeout)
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
        signals.recv_timeout(SETTLE * 3),
        Err(mpsc::RecvTimeoutError::Timeout)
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
    assert!(matches!(
        signals.recv_timeout(Duration::from_secs(3)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    cache_file::store(&cache, &next.cache_text()).unwrap();
    let (sender, signals) = mpsc::channel();
    let (_worker, answer) = start_with(cache.clone(), Some(next), sender, connect()).unwrap();
    let default = PortalAppearance::default();
    assert_eq!(
        answer.reply.recv_timeout(Duration::from_secs(3)).unwrap(),
        default
    );
    assert!(matches!(
        signals.recv_timeout(Duration::from_secs(3)),
        Ok(Signal::Portal(value)) if value == default
    ));
    assert_eq!(cached(&cache), Some(default));
    fixture.cleanup();
}

#[test]
fn a_slow_initial_portal_read_is_bounded_and_cancellable() {
    let fixture = Fixture::new("slow-portal");
    let (sender, signals) = mpsc::channel();
    let (worker, answer) = start_with(
        fixture.path().join("never"),
        None,
        sender,
        future::pending(),
    )
    .unwrap();
    assert_eq!(answer.wait(), None);
    drop(worker);
    assert!(matches!(
        signals.recv_timeout(Duration::from_secs(3)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    fixture.cleanup();
}
