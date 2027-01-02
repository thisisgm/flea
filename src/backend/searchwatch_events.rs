use super::*;
use std::io::{self, ErrorKind};

const READ_LIMIT: usize = 16;

#[cfg(test)]
thread_local! {
    static FOLLOW_UP_READ_LIMIT: std::cell::Cell<usize> = const { std::cell::Cell::new(READ_LIMIT) };
    static INTERRUPTED_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn read_events(fd: c_int, bytes: &mut [u8]) -> io::Result<usize> {
    #[cfg(test)]
    if INTERRUPTED_READS.get() != 0 {
        INTERRUPTED_READS.set(INTERRUPTED_READS.get() - 1);
        return Err(ErrorKind::Interrupted.into());
    }
    // SAFETY: The watch keeps fd open for this read, and bytes refers to a writable stack
    // buffer of bytes.len() bytes for the duration of the syscall.
    let count = unsafe { read(fd, bytes.as_mut_ptr().cast(), bytes.len()) };
    if count < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(count as usize)
    }
}

pub(in crate::backend) use super::arrivals::LostTouch;

impl Core {
    // Landing synchronously drains the kernel queue, including a burst the pump has already read.
    #[cfg(test)]
    pub(crate) fn flush(&self) {
        let _ = self.read_inner(true, READ_LIMIT);
    }

    #[cfg(test)]
    pub(crate) fn with_interrupted_reads(run: impl FnOnce()) {
        INTERRUPTED_READS.set(READ_LIMIT);
        run();
        assert_eq!(INTERRUPTED_READS.get(), 0);
    }

    #[cfg(test)]
    pub(crate) fn with_follow_up_read_limit(limit: usize, run: impl FnOnce()) {
        let previous = FOLLOW_UP_READ_LIMIT.replace(limit);
        run();
        FOLLOW_UP_READ_LIMIT.set(previous);
    }

    #[cfg(test)]
    pub(crate) fn wait_touched(&self, rel: &Path) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let _ = self.read_inner(true, READ_LIMIT);
            let seen = {
                let state = self
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.delta.touched_all
                    || state.delta.touched.contains(rel)
                    || state.delta.failed
                    || state.delta.kernel_overflow
            };
            if seen {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "search watch did not observe metadata touch for {}",
                rel.display()
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[cfg(test)]
    pub(crate) fn assert_touch_cap_saturated(&self) {
        self.flush();
        let state = self.state.lock().unwrap();
        assert!(!state.delta.kernel_overflow, "kernel queue overflowed");
        assert!(!state.delta.failed, "recursive watch failed");
        assert!(state.delta.touched_all, "touch cap did not saturate");
    }

    #[cfg(test)]
    pub(crate) fn wait_structural(&self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let _ = self.read_inner(true, READ_LIMIT);
            let seen = {
                let state = self
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.delta.has_structural()
            };
            if seen {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "search watch did not observe structural delta"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    // Pump-side drain: ingests kernel events into the pending delta without signalling the loop yet.
    pub(crate) fn read_burst(&self) -> Burst {
        self.read_inner(false, READ_LIMIT).0
    }

    pub(crate) fn signal_pending(&self) -> bool {
        let mut state = self.lock_state();
        if state.delta.is_empty() && !self.unmounted() {
            return false;
        }
        self.signal(&mut state);
        true
    }

    // Drains immediately when only metadata touches (or nothing) are queued; leaves structural/unmount deltas intact.
    pub(crate) fn drain_if_meta_only(&self) -> Option<Delta> {
        let _ = self.read_inner(false, READ_LIMIT);
        if self.unmounted() {
            return None;
        }
        let mut state = self.lock_state();
        if state.delta.has_structural() {
            return None;
        }
        state.signalled = false;
        Some(std::mem::take(&mut state.delta))
    }

    fn read_inner(&self, signal_now: bool, limit: usize) -> (Burst, bool) {
        let _reader = self.reader.lock().unwrap();
        let Some(fd) = self
            .state
            .lock()
            .unwrap()
            .fd
            .as_ref()
            .map(AsRawFd::as_raw_fd)
        else {
            return (Burst::default(), false);
        };
        let mut out = Burst::default();
        let mut bytes = [0u8; 65536];
        for _ in 0..limit {
            match read_events(fd, &mut bytes) {
                Ok(count) if count > 0 => {
                    let got = self.ingest_inner(&bytes[..count], signal_now);
                    out.any |= got.any;
                    out.structural |= got.structural;
                    out.urgent |= got.urgent;
                    continue;
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == ErrorKind::WouldBlock => return (out, true),
                _ => {}
            }
            self.failed();
            out.any = true;
            out.structural = true;
            out.urgent = true;
            return (out, false);
        }
        (out, false)
    }

    pub(crate) fn drain(&self) -> Delta {
        let mut state = self.state.lock().unwrap();
        state.signalled = false;
        let mut delta = std::mem::take(&mut state.delta);
        if delta.kernel_overflow {
            delta.dirs.extend(state.paths.keys().cloned());
            delta.dirs.insert(PathBuf::new());
        }
        delta
    }

    pub(crate) fn resolve_arrivals(&self, delta: &mut Delta) {
        if delta.kernel_overflow {
            return;
        }
        let Some(missing) = delta.file_arrivals.resolve_links(&self.root) else {
            return;
        };
        // Trust the link count only after checking for queued breaks in name continuity.
        #[cfg(test)]
        let limit = FOLLOW_UP_READ_LIMIT.get();
        #[cfg(not(test))]
        let limit = READ_LIMIT;
        let (_, drained) = self.read_inner(true, limit);
        let relocated = {
            let state = self.lock_state();
            let pending = &state.delta;
            delta.file_arrivals.check_departures(
                &pending.file_arrivals,
                !drained || pending.kernel_overflow || pending.failed,
                &missing,
            )
        };
        if relocated.is_empty() {
            return;
        }
        if !FileArrivals::verify_single_links(&self.root, &relocated) {
            delta.file_arrivals.lose_paths();
            return;
        }
        let (_, drained) = self.read_inner(true, limit);
        let state = self.lock_state();
        let pending = &state.delta;
        delta.file_arrivals.confirm_relocated(
            &pending.file_arrivals,
            !drained || pending.kernel_overflow || pending.failed,
            &relocated,
        );
    }

    // A burst pairs move cookies and records raw relative paths before any subscriber is woken.
    #[cfg(test)]
    pub(crate) fn ingest(&self, bytes: &[u8]) {
        let _ = self.ingest_inner(bytes, true);
    }

    fn ingest_inner(&self, bytes: &[u8], signal_now: bool) -> Burst {
        let mut state = self.state.lock().unwrap();
        let mut offset = 0;
        let mut moves = HashMap::new();
        let mut file_moves = arrivals::PendingFileMoves::new();
        let mut out = Burst::default();
        while offset + 16 <= bytes.len() {
            let wd = i32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap());
            let mask = u32::from_ne_bytes(bytes[offset + 4..offset + 8].try_into().unwrap());
            let cookie = u32::from_ne_bytes(bytes[offset + 8..offset + 12].try_into().unwrap());
            let len =
                u32::from_ne_bytes(bytes[offset + 12..offset + 16].try_into().unwrap()) as usize;
            let Some(end) = offset
                .checked_add(16)
                .and_then(|at| at.checked_add(len))
                .filter(|&end| end <= bytes.len())
            else {
                state.delta.kernel_overflow = true;
                out = Burst {
                    any: true,
                    structural: true,
                    urgent: true,
                };
                break;
            };
            let name = &bytes[offset + 16..end];
            let name = &name[..name
                .iter()
                .position(|&byte| byte == 0)
                .unwrap_or(name.len())];
            offset = end;
            if mask & OVERFLOW != 0 {
                state.delta.kernel_overflow = true;
                out = Burst {
                    any: true,
                    structural: true,
                    urgent: true,
                };
                continue;
            }
            if mask & IGNORED != 0 && state.retired.remove(&wd) {
                continue;
            }
            if state.retired.contains(&wd) {
                continue;
            }
            let Some(rel) = state.dirs.get(&wd).cloned() else {
                continue;
            };
            if mask & UNMOUNT != 0 {
                self.unmounted.store(true, Ordering::Release);
                out.urgent = true;
            }
            if mask & (IGNORED | UNMOUNT) != 0 {
                state.dirs.remove(&wd);
                state.paths.remove(&rel);
                if rel.as_os_str().is_empty() || mask & UNMOUNT != 0 {
                    state.delta.failed = true;
                    out.urgent = true;
                }
            }
            if mask & (DELETE_SELF | MOVE_SELF | IGNORED | UNMOUNT) != 0 {
                state.delta.resets.insert(rel.clone());
                state
                    .delta
                    .dirs
                    .insert(rel.parent().unwrap_or(Path::new("")).to_path_buf());
                if rel.as_os_str().is_empty() {
                    state.delta.failed = true;
                    out.urgent = true;
                }
                out.any = true;
                out.structural = true;
                continue;
            }
            let is_dot_hidden = name == crate::backend::scan::dot_hidden::NAME.as_bytes();
            if !self.hidden && name.first() == Some(&b'.') {
                // .hidden changes sibling visibility, so its directory must be re-read.
                if is_dot_hidden {
                    state.delta.dirs.insert(rel.clone());
                    state.delta.record_touched(rel);
                    out.any = true;
                    out.structural = true;
                }
                continue;
            }
            if mask & STRUCTURAL != 0 || is_dot_hidden {
                state.delta.dirs.insert(rel.clone());
                // Any entry change moves the folder's own date, even when no name is left changed.
                state.delta.record_touched(rel.clone());
                out.any = true;
                out.structural = true;
                // Atomic rename over an existing file leaves names unchanged, so track the target for row refresh.
                if !name.is_empty() {
                    let path = rel.join(std::ffi::OsStr::from_bytes(name));
                    if mask & (MOVED_TO | CREATE) != 0 {
                        state.delta.file_arrivals.arrive_event(
                            &mut file_moves,
                            &path,
                            mask,
                            cookie,
                        );
                        state
                            .delta
                            .record_row_touch(path.clone(), RowTouch::Destination);
                    }
                    if mask & (DELETE | MOVED_FROM) != 0 {
                        state.delta.file_arrivals.depart_event(
                            &mut file_moves,
                            path.clone(),
                            mask,
                            cookie,
                        );
                    }
                    if mask & ISDIR != 0 && mask & STRUCTURAL != 0 {
                        state.delta.resets.insert(path);
                    }
                } else if mask & ISDIR != 0 && mask & STRUCTURAL != 0 {
                    state.delta.resets.insert(rel.clone());
                }
                if cookie != 0 && mask & MOVED_FROM != 0 {
                    moves.insert(cookie, rel);
                } else if cookie != 0
                    && mask & MOVED_TO != 0
                    && let Some(from) = moves.remove(&cookie)
                {
                    state.delta.dirs.insert(from);
                }
            } else if mask & (ATTRIB | CLOSE_WRITE) != 0 {
                let target = if name.is_empty() {
                    rel
                } else {
                    rel.join(std::ffi::OsStr::from_bytes(name))
                };
                let kind = if mask & ATTRIB != 0 {
                    RowTouch::Changed
                } else {
                    RowTouch::Close
                };
                state.delta.record_row_touch(target, kind);
                out.any = true;
            }
        }
        state.delta.file_arrivals.flush_moves(file_moves);
        if offset != bytes.len() {
            state.delta.kernel_overflow = true;
            out = Burst {
                any: true,
                structural: true,
                urgent: true,
            };
        }
        if signal_now && (!state.delta.is_empty() || self.unmounted()) {
            self.signal(&mut state);
        }
        out
    }

    pub(crate) fn failed(&self) {
        let mut state = self.state.lock().unwrap();
        state.delta.failed = true;
        self.signal(&mut state);
    }
}
