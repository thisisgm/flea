use crate::backend::child::{poll, PollFd};
use std::{
    cell::RefCell,
    fs::File,
    io::{self, Read},
    os::fd::AsRawFd,
    sync::Arc,
    time::{Duration, Instant},
};

const POLLPRI: i16 = 2;
const MOUNTINFO: &str = "/proc/self/mountinfo";
const MOUNTINFO_TTL: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Cache<T> {
    snapshot: Option<(Instant, T, Arc<str>)>,
}

impl<T> Cache<T> {
    fn read(
        &mut self,
        now: Instant,
        unchanged: impl FnOnce(&T) -> bool,
        reload: impl FnOnce() -> io::Result<(T, String)>,
    ) -> io::Result<Arc<str>> {
        if let Some((at, source, body)) = &self.snapshot {
            if now.duration_since(*at) < MOUNTINFO_TTL && unchanged(source) {
                return Ok(body.clone());
            }
        }
        self.snapshot = None;
        let (source, body) = reload()?;
        if body.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "empty mount table",
            ));
        }
        let body: Arc<str> = body.into();
        self.snapshot = Some((now, source, body.clone()));
        Ok(body)
    }
}

pub(crate) fn mountinfo() -> io::Result<Arc<str>> {
    #[cfg(test)]
    if let Some(body) = super::TEST_BODY.with(|slot| slot.borrow().clone()) {
        return Ok(body.into());
    }
    thread_local! {
        static MOUNTS: RefCell<Cache<File>> = const { RefCell::new(Cache { snapshot: None }) };
    }
    MOUNTS.with_borrow_mut(|cache| cache.read(Instant::now(), unchanged, load))
}

// The open proc fd reports mount changes as POLLPRI/POLLERR, independently of the TTL.
fn unchanged(source: &File) -> bool {
    let mut watch = PollFd {
        fd: source.as_raw_fd(),
        events: POLLPRI,
        revents: 0,
    };
    unsafe { poll(&mut watch, 1, 0) == 0 }
}

fn load() -> io::Result<(File, String)> {
    let mut source = File::open(MOUNTINFO)?;
    let mut body = String::new();
    source.read_to_string(&mut body)?;
    Ok((source, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mount_change_inside_the_ttl_routes_the_next_stat_through_the_deadline() {
        let now = Instant::now();
        let mut cache = Cache::default();
        let local = "1 0 8:1 / / rw - ext4 /dev/a rw\n";
        let mount = crate::backend::testdir::TestDir::new("mount-cache");
        let path = mount.path();
        let remote = format!(
            "{local}2 1 0:2 / {} rw - fuse.sshfs sshfs rw\n",
            path.display()
        );
        let body = cache
            .read(now, |_| true, || Ok(((), local.into())))
            .unwrap();
        assert!(!super::super::is_remote(path, &body));
        let body = cache.read(now, |_| false, || Ok(((), remote))).unwrap();
        let (release, blocked) = std::sync::mpsc::channel();
        let result = super::super::call_with(
            path,
            &body,
            "window",
            Duration::from_millis(10),
            Duration::ZERO,
            move || blocked.recv_timeout(Duration::from_secs(2)),
        );
        assert!(result.is_err(), "a mounted FUSE stat must leave the loop");
        release.send(()).unwrap();
    }

    #[test]
    fn a_failed_reload_discards_the_old_snapshot_and_retries() {
        let now = Instant::now();
        let mut cache = Cache::default();
        cache
            .read(now, |_| true, || Ok(((), "old".into())))
            .unwrap();
        assert!(cache
            .read(
                now,
                |_| false,
                || Err(io::ErrorKind::PermissionDenied.into())
            )
            .is_err());
        assert_eq!(
            &*cache
                .read(now, |_| true, || Ok(((), "new".into())))
                .unwrap(),
            "new"
        );
    }
}
