use super::*;

#[zbus::interface(name = "org.freedesktop.portal.Settings")]
impl Unstable {
    fn read_all(&self, namespaces: Vec<String>) -> zbus::fdo::Result<HashMap<String, Settings>> {
        assert_eq!(namespaces, [APPEARANCE]);
        self.reads.send(()).unwrap();
        match self.scheme.load(Ordering::Relaxed) {
            0 => Err(zbus::fdo::Error::NoReply("portal exited".into())),
            scheme => Ok(HashMap::from([(
                APPEARANCE.into(),
                HashMap::from([("color-scheme".into(), owned(scheme))]),
            )])),
        }
    }
}

struct Unstable {
    scheme: Arc<AtomicU32>,
    reads: mpsc::Sender<()>,
}

#[test]
fn dying_portal_reads_back_off_to_the_cap_and_reset_after_success() {
    let (_bus, address) = Bus::new();
    let (reads, read) = mpsc::channel();
    let scheme = Arc::new(AtomicU32::new(0));
    let portal = future::block_on(
        Builder::address(address.as_str())
            .unwrap()
            .name(DESTINATION)
            .unwrap()
            .serve_at(
                PATH,
                Unstable {
                    scheme: scheme.clone(),
                    reads,
                },
            )
            .unwrap()
            .build(),
    )
    .unwrap();
    let (pauses, pause) = mpsc::channel();
    let (allow, allowed) = async_channel::bounded(1);
    let timer = move |delay| {
        pauses.send(delay).unwrap();
        let allowed = allowed.clone();
        async move {
            allowed.recv().await.unwrap();
        }
    };
    let (sender, signals) = async_channel::unbounded();
    let fixture = Fixture::new("portal-dying");
    let connect = move || {
        let address = address.clone();
        async move { Builder::address(address.as_str())?.build().await }
    };
    let (worker, _) = start_with_timer(
        fixture.path().join("appearance"),
        None,
        sender,
        connect,
        RETRY_INITIAL,
        timer,
    )
    .unwrap();
    let guard = Duration::from_secs(3);
    let emitter = SignalEmitter::new(&portal, PATH).unwrap();
    let changed = || {
        future::block_on(Mock::setting_changed(
            &emitter,
            APPEARANCE,
            "color-scheme",
            1_u32.into(),
        ))
        .unwrap();
    };
    let advance = |expected| {
        changed();
        assert_eq!(pause.recv_timeout(guard), Ok(expected));
        assert!(matches!(read.try_recv(), Err(mpsc::TryRecvError::Empty)));
        allow.send_blocking(()).unwrap();
        read.recv_timeout(guard).unwrap();
    };

    read.recv_timeout(guard).unwrap();
    for expected in [
        RETRY_INITIAL,
        RETRY_INITIAL * 2,
        RETRY_INITIAL * 4,
        RETRY_INITIAL * 8,
        RETRY_INITIAL * 16,
        RETRY_MAX,
        RETRY_MAX,
    ] {
        advance(expected);
    }
    scheme.store(1, Ordering::Relaxed);
    advance(RETRY_MAX);
    assert!(matches!(
        receive(&signals, Instant::now() + guard),
        Ok(Some(Signal::Portal(value))) if value.scheme == 1
    ));
    scheme.store(0, Ordering::Relaxed);
    changed();
    read.recv_timeout(guard).unwrap();
    advance(RETRY_INITIAL);
    drop(worker);
    fixture.cleanup();
}
