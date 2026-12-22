use std::{
    io::{self, Read},
    os::{fd::AsRawFd, unix::net::UnixStream},
    sync::{
        atomic::{AtomicI32, Ordering},
        OnceLock,
    },
};

static SIGNAL_FD: AtomicI32 = AtomicI32::new(-1);
static SOCKETS: OnceLock<(UnixStream, UnixStream)> = OnceLock::new();

unsafe extern "C" {
    fn __errno_location() -> *mut i32;
    fn send(fd: i32, buffer: *const u8, length: usize, flags: i32) -> isize;
}

pub(super) fn enable() -> io::Result<()> {
    if SOCKETS.get().is_none() {
        let (read, write) = UnixStream::pair()?;
        read.set_nonblocking(true)?;
        write.set_nonblocking(true)?;
        let _ = SOCKETS.set((read, write));
    }
    let (_, write) = SOCKETS.get().expect("wake sockets initialized");
    SIGNAL_FD.store(write.as_raw_fd(), Ordering::Relaxed);
    Ok(())
}

pub(super) fn ring() {
    const MSG_NOSIGNAL: i32 = 0x4000;
    let fd = SIGNAL_FD.load(Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: Linux errno is thread-local, send is signal-safe, and the nonblocking fd lives for the process.
        unsafe {
            let errno = __errno_location();
            let saved = *errno;
            send(fd, [1].as_ptr(), 1, MSG_NOSIGNAL);
            *errno = saved;
        }
    }
}

pub(super) fn fd() -> i32 {
    SOCKETS.get().map_or(-1, |(read, _)| read.as_raw_fd())
}

pub(super) fn drain() {
    if let Some((read, _)) = SOCKETS.get() {
        let mut read = read;
        let mut buffer = [0; 256];
        loop {
            match read.read(&mut buffer) {
                Ok(count) if count > 0 => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                _ => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{model, preview, terminal};
    use crate::{backend::testdir::TestDir, jsondoc};
    use std::{env, process::Command};

    const CHILD_ENV: &str = "FLEA_TUI_PREVIEW_WAKE_CHILD";
    const TEST_NAME: &str = "tui::wake::tests::a_text_preview_rings_the_loop_when_its_body_lands";

    // The first frame is held for this body, so a read that lands without a ring costs it the loop's 100 ms poll.
    #[test]
    fn a_text_preview_rings_the_loop_when_its_body_lands() {
        if env::var_os(CHILD_ENV).is_none() {
            let output = Command::new(env::current_exe().unwrap())
                .args(["--exact", TEST_NAME, "--nocapture"])
                .env(CHILD_ENV, "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                output.status.success() && stdout.contains("1 passed"),
                "isolated wake check failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
            return;
        }
        super::enable().unwrap();
        let folder = TestDir::new("tui-preview-wake");
        folder.file("note.txt", "body");
        let mut m = model::Model::new(folder.path().into(), &jsondoc::Json::Null);
        let row = jsondoc::parse(r#"{"n":"note.txt","s":4,"i":"text-plain"}"#).unwrap();
        m.rows.insert(0, model::Row::parse(&row, &[]));
        m.total = 1;
        super::drain();
        preview::load(&mut m, true);
        let ready = terminal::wait_fds([super::fd()], 2_000).unwrap();
        assert_ne!(ready, 0, "the body landed and nothing woke the loop");
        preview::poll(&mut m);
        assert_eq!(m.preview_body, "body");
    }
}
