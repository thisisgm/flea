use super::*;

#[test]
fn queued_cancellation_reports_stopped_and_unexpected_disconnect_remains_a_failure() {
    for (cancelled, expected) in [
        (true, "plugin stopped"),
        (false, "plugin worker disconnected"),
    ] {
        let (requests, receive) = mpsc::sync_channel::<Message>(1);
        let stop = Arc::new(Stop::new());
        let cancelled_stop = stop.clone();
        let worker = thread::spawn(move || {
            let call = receive.recv().unwrap();
            if cancelled {
                cancelled_stop.set();
            }
            drop(call);
        });
        let runtime = Runtime(Arc::new(Inner {
            requests,
            stop,
            busy: AtomicBool::new(false),
            failure: Arc::new(Mutex::new(None)),
            pending_settings: Arc::new(Mutex::new(None)),
            worker: Mutex::new(Some(worker)),
            timeout: Duration::from_secs(1),
        }));
        assert_eq!(runtime.ensure_ready().unwrap_err(), expected);
    }
}

#[test]
fn a_busy_worker_is_woken_once_for_the_latest_settings() {
    let (requests, receive) = mpsc::sync_channel(1);
    let pending_settings = Arc::new(Mutex::new(None));
    let runtime = Runtime(Arc::new(Inner {
        requests,
        stop: Arc::new(Stop::new()),
        busy: AtomicBool::new(true),
        failure: Arc::new(Mutex::new(None)),
        pending_settings: pending_settings.clone(),
        worker: Mutex::new(None),
        timeout: Duration::from_secs(1),
    }));
    let settings = |value| Json::Obj(vec![("receiving".into(), Json::Bool(value))]);
    runtime.refresh_settings(settings(false)).unwrap();
    runtime.refresh_settings(settings(true)).unwrap();
    assert!(matches!(receive.try_recv(), Ok(Message::Wake)));
    assert!(matches!(receive.try_recv(), Err(mpsc::TryRecvError::Empty)));
    assert_eq!(pending_settings.lock().unwrap().take(), Some(settings(true)));
}
