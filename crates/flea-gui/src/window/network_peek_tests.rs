//! SMB repair peek runs on a dedicated OS thread rather than GPUI's shared background executor.
use super::*;
use crate::backend::Backend;
use crate::g2::device_rail::process::{Event, Handle, Job, Outcome, Runner};
use crate::state::tests::shell_with;
use crate::window::rail::mount_with_source;
use gpui::{AnyView, TestAppContext};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::rc::Rc;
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
    fn watch_open(path: &std::path::Path) -> Self {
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

struct IdleRunner;

impl Runner for IdleRunner {
    fn start(&self, _job: Job) -> Handle {
        let (handle, send) = Handle::detached();
        let _ = send.try_send(Event::Exited(Outcome::default()));
        handle
    }
}

fn scratch_dir(tag: &str) -> PathBuf {
    let output = std::process::Command::new("mktemp")
        .args(["-d", &format!("/tmp/flea-l8-peek-{tag}.XXXXXXXX")])
        .output()
        .unwrap();
    assert!(output.status.success());
    let root = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
    root
}

#[gpui::test]
fn l8_network_peek_runs_off_shared_background_executor(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let root = scratch_dir("off-bg");
    let target = root.join("share");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("hello.txt"), "ok").unwrap();
    let watch = Inotify::watch_open(&target);

    let (backend, _lines) = Backend::test_lines();
    let runner: Rc<dyn Runner> = Rc::new(IdleRunner);
    let (shell, mut cx) = cx.add_window_view(|window, cx| {
        let mut shell = shell_with(backend, cx);
        let mut join = mount_with_source(
            shell.locale.catalog.clone(),
            &shell.launch.settings.data,
            0,
            runner.clone(),
            Some("testhost".into()),
            None,
            cx,
        );
        join.network_runner = runner;
        shell.slots.rail = Some(AnyView::from(join.host.clone()));
        shell.rail = Some(join);
        shell.ensure_network(window, cx);
        shell
    });
    cx.run_until_parked();

    let path = target.to_string_lossy().into_owned();
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.network_service(
            &Effect::Peek {
                generation: 1,
                path: path.clone(),
                count: 16,
            },
            window,
            cx,
        );
    });

    // Without running GPUI's background executor, a dedicated OS thread must already open the directory.
    let opened_off_executor = watch.wait_open(Duration::from_millis(500));
    cx.run_until_parked();
    shell.update(&mut cx, |shell, cx| shell.quit(cx));
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        opened_off_executor,
        "network_peek must run std::fs::read_dir on a dedicated OS thread, not GPUI's shared background executor"
    );
}
