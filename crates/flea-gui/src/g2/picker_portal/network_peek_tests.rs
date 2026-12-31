//! Picker SMB repair peeks run on a dedicated OS thread rather than GPUI's shared background executor.
use super::super::tests::fixture::{fixture, Fixture};
use super::*;
use crate::g2::device_rail::process::{Event as ChildEvent, Handle, Job, Outcome, Runner};
use gpui::TestAppContext;
use std::cell::RefCell;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, Instant};

const IN_NONBLOCK: i32 = 0o4000;
const IN_CLOEXEC: i32 = 0o2000000;
const IN_OPEN: u32 = 0x0000_0020;

unsafe extern "C" {
    fn inotify_init1(flags: i32) -> i32;
    fn inotify_add_watch(fd: i32, pathname: *const std::ffi::c_char, mask: u32) -> i32;
    fn read(fd: i32, buf: *mut std::ffi::c_void, count: usize) -> isize;
    fn close(fd: i32) -> i32;
}

struct Inotify(i32);

impl Inotify {
    fn watch_open(path: &Path) -> Self {
        // SAFETY: inotify_init1 takes plain flag integers and returns a new fd or -1.
        let fd = unsafe { inotify_init1(IN_NONBLOCK | IN_CLOEXEC) };
        assert!(fd >= 0, "inotify_init1 failed");
        let cpath = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: fd is a valid inotify descriptor and cpath is NUL-terminated.
        let wd = unsafe { inotify_add_watch(fd, cpath.as_ptr(), IN_OPEN) };
        assert!(wd >= 0, "inotify_add_watch failed");
        Self(fd)
    }

    fn wait_open(&self, limit: Duration) -> bool {
        let mut buf = [0u8; 4096];
        let started = Instant::now();
        while started.elapsed() < limit {
            // SAFETY: fd is a valid nonblocking inotify descriptor and buf is writable.
            let n = unsafe { read(self.0, buf.as_mut_ptr().cast(), buf.len()) };
            if n > 0 {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }
}

impl Drop for Inotify {
    fn drop(&mut self) {
        // SAFETY: fd was opened by inotify_init1 and is closed once on Drop.
        unsafe { close(self.0) };
    }
}

#[derive(Default)]
struct QueuedRunner {
    jobs: RefCell<Vec<(Vec<String>, async_channel::Sender<ChildEvent>)>>,
}

impl Runner for QueuedRunner {
    fn start(&self, job: Job) -> Handle {
        let (handle, sender) = Handle::detached();
        self.jobs.borrow_mut().push((job.argv, sender));
        handle
    }
}

impl QueuedRunner {
    fn finish(&self, head: &[&str], code: i32, stdout: &str) {
        let mut jobs = self.jobs.borrow_mut();
        let index = jobs
            .iter()
            .position(|(argv, _)| {
                argv.iter()
                    .map(String::as_str)
                    .take(head.len())
                    .eq(head.iter().copied())
            })
            .unwrap_or_else(|| panic!("no {head:?} job was started"));
        let (_, sender) = jobs.remove(index);
        sender
            .try_send(ChildEvent::Exited(Outcome {
                code,
                stdout: stdout.into(),
                stderr: String::new(),
            }))
            .unwrap();
    }
}

fn open_picker(cx: &mut TestAppContext) -> (Fixture, Rc<QueuedRunner>) {
    cx.scheduler().allow_parking();
    let runner = Rc::new(QueuedRunner::default());
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let cloned = runner.clone();
    f.update(|picker, cx| picker.start_network(cloned, cx));
    f.cx.run_until_parked();
    (f, runner)
}

fn smb_entry(uri: &str) -> RailEntry {
    RailEntry {
        group: Group::Network,
        kind: Kind::Share,
        label: "Share".into(),
        uri: uri.into(),
        mounted: Some(true),
        ..Default::default()
    }
}

#[gpui::test]
fn picker_network_peek_runs_off_shared_background_executor(cx: &mut TestAppContext) {
    let (mut f, _runner) = open_picker(cx);
    let target = f.root.0.join("share");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("hello.txt"), "ok").unwrap();
    let watch = Inotify::watch_open(&target);
    let path = target.to_string_lossy().into_owned();

    f.update(|picker, cx| {
        picker.network_effect(
            &Effect::Peek {
                generation: 1,
                path: path.clone(),
                count: 16,
            },
            cx,
        );
    });

    // Without running GPUI's background executor, a dedicated OS thread must already open the directory.
    let opened_off_executor = watch.wait_open(Duration::from_millis(500));
    f.cx.run_until_parked();
    f.update(|picker, cx| picker.stop_places(cx));
    f.cx.run_until_parked();
    assert!(
        opened_off_executor,
        "Picker::network_peek must run std::fs::read_dir on a dedicated OS thread, not GPUI's shared background executor"
    );
}

#[gpui::test]
fn picker_network_peek_opens_existing_repair_directory(cx: &mut TestAppContext) {
    let (mut f, runner) = open_picker(cx);
    let target = f.root.0.join("smb-share:server=nas,share=test");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("alpha.txt"), "ok").unwrap();
    let target_text = target.to_string_lossy().into_owned();

    let entry = smb_entry("smb://dan@nas/test");
    f.update(|picker, cx| picker.open_network(&entry, cx));
    f.cx.run_until_parked();
    runner.finish(&["gio", "info"], 0, &format!("local path: {target_text}\n"));

    f.settle_children(|f| f.read(|picker| picker.listing.location == target_text));
    assert_eq!(
        f.read(|picker| picker.rail.network.as_ref().unwrap().waiting),
        None
    );
    f.update(|picker, cx| picker.stop_places(cx));
    f.cx.run_until_parked();
}

#[gpui::test]
fn picker_network_peek_reports_missing_directory_failure(cx: &mut TestAppContext) {
    let (mut f, runner) = open_picker(cx);
    let missing = f.root.0.join("smb-share:server=nas,share=missing");
    let missing_text = missing.to_string_lossy().into_owned();

    let entry = smb_entry("smb://dan@nas/missing");
    f.update(|picker, cx| picker.open_network(&entry, cx));
    f.cx.run_until_parked();
    runner.finish(
        &["gio", "info"],
        0,
        &format!("local path: {missing_text}\n"),
    );

    f.settle_children(|f| {
        f.read(|picker| {
            picker.rail.network.as_ref().unwrap().waiting.is_none()
                && picker.message.as_ref().is_some_and(|m| m.error)
        })
    });
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
    f.update(|picker, cx| picker.stop_places(cx));
    f.cx.run_until_parked();
}

#[gpui::test]
fn picker_network_peek_abandons_dropped_task_cleanly(cx: &mut TestAppContext) {
    let (mut f, _runner) = open_picker(cx);
    let target = f.root.0.join("abandoned");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("item.txt"), "ok").unwrap();
    let watch = Inotify::watch_open(&target);
    let target_text = target.to_string_lossy().into_owned();

    f.update(|picker, cx| {
        picker.network_effect(
            &Effect::Peek {
                generation: 1,
                path: target_text.clone(),
                count: 8,
            },
            cx,
        );
        picker.cancel_network(cx);
        picker.stop_places(cx);
    });

    let _ = watch.wait_open(Duration::from_millis(200));
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
    assert_eq!(
        f.read(|picker| picker.rail.network.as_ref().unwrap().waiting),
        None
    );
}
