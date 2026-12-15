use super::{
    devices,
    listing::POLL_MS,
    process::{Event, Handle, Job, Outcome, Runner},
    source::Source,
    watch::{DeviceWatch, WatchEvent, SETTLE},
};
use flea::jsondoc::Json;
use gpui::{AppContext, TestAppContext};
use std::{cell::RefCell, os::unix::net::UnixDatagram, rc::Rc, time::Duration};

#[derive(Default)]
struct CountingRunner {
    lsblk: RefCell<usize>,
    gio: RefCell<usize>,
}

impl CountingRunner {
    fn lsblk(&self) -> usize {
        *self.lsblk.borrow()
    }

    fn gio(&self) -> usize {
        *self.gio.borrow()
    }
}

impl Runner for CountingRunner {
    fn start(&self, job: Job) -> Handle {
        let (handle, send) = Handle::detached();
        let stdout = match job.argv[0].as_str() {
            "lsblk" => {
                *self.lsblk.borrow_mut() += 1;
                r#"{"blockdevices":[]}"#.to_owned()
            }
            "gio" => {
                *self.gio.borrow_mut() += 1;
                String::new()
            }
            _ => String::new(),
        };
        send.try_send(Event::Exited(Outcome {
            stdout,
            ..Outcome::default()
        }))
        .unwrap();
        handle
    }
}

#[gpui::test]
fn kernel_watch_without_inotify_parks_devices_but_keeps_listing_fallback_poll(
    cx: &mut TestAppContext,
) {
    let (_writer, uevent) = UnixDatagram::pair().unwrap();
    uevent.set_nonblocking(true).unwrap();
    let (_mount_writer, mountinfo) = UnixDatagram::pair().unwrap();
    let (_watch, wakes) =
        DeviceWatch::start_with(Some(mountinfo.into()), Some(uevent.into()), None, SETTLE);

    let first = wakes
        .recv_blocking()
        .expect("watch reports kernel-only coverage when inotify is absent");
    assert_eq!(first, WatchEvent::KernelOnly);

    let runner = Rc::new(CountingRunner::default());
    let (send, manual) = async_channel::unbounded();
    let source = cx.new(|_| {
        Source::new(runner.clone(), Some("testhost".into()), &Json::Null).with_watch_wakes(manual)
    });
    source.update(cx, |source, cx| source.set_polling(true, cx));
    cx.run_until_parked();
    send.try_send(first).unwrap();
    cx.run_until_parked();
    let lsblk_armed = runner.lsblk();
    let gio_armed = runner.gio();

    cx.executor()
        .advance_clock(Duration::from_millis(devices::POLL_MS * 3));
    cx.run_until_parked();
    assert_eq!(
        runner.lsblk(),
        lsblk_armed,
        "devices stay parked with working kernel watches"
    );

    cx.executor()
        .advance_clock(Duration::from_millis(POLL_MS + 100));
    cx.run_until_parked();
    assert!(
        runner.gio() > gio_armed,
        "saved shares keep fallback polling when inotify is unavailable"
    );
}

#[gpui::test]
fn losing_directory_watch_mid_run_resumes_listing_fallback_poll(cx: &mut TestAppContext) {
    let runner = Rc::new(CountingRunner::default());
    let (send, wakes) = async_channel::unbounded();
    let source = cx.new(|_| {
        Source::new(runner.clone(), Some("testhost".into()), &Json::Null).with_watch_wakes(wakes)
    });
    source.update(cx, |source, cx| source.set_polling(true, cx));
    cx.run_until_parked();
    send.try_send(WatchEvent::Armed).unwrap();
    cx.run_until_parked();
    let gio_armed = runner.gio();

    cx.executor()
        .advance_clock(Duration::from_millis(POLL_MS * 2));
    cx.run_until_parked();
    assert_eq!(
        runner.gio(),
        gio_armed,
        "full coverage keeps listing parked while idle"
    );

    send.try_send(WatchEvent::KernelOnly).unwrap();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(Duration::from_millis(POLL_MS + 100));
    cx.run_until_parked();
    assert!(
        runner.gio() > gio_armed,
        "losing inotify resumes the saved-share fallback poll"
    );
}
