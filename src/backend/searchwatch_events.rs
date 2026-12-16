use super::*;

impl Core {
    // Landing synchronously drains the kernel queue, including a burst the pump has already read.
    pub(crate) fn flush(&self) {
        let _reader = self.reader.lock().unwrap();
        let Some(fd) = self
            .state
            .lock()
            .unwrap()
            .fd
            .as_ref()
            .map(AsRawFd::as_raw_fd)
        else {
            return;
        };
        let mut bytes = [0u8; 65536];
        for _ in 0..16 {
            let count = unsafe { read(fd, bytes.as_mut_ptr().cast(), bytes.len()) };
            if count > 0 {
                self.ingest(&bytes[..count as usize]);
                continue;
            }
            if count < 0 {
                match std::io::Error::last_os_error().kind() {
                    std::io::ErrorKind::Interrupted => continue,
                    std::io::ErrorKind::WouldBlock => return,
                    _ => {}
                }
            }
            self.failed();
            return;
        }
    }

    pub(crate) fn drain(&self) -> Delta {
        let mut state = self.state.lock().unwrap();
        state.signalled = false;
        let mut delta = std::mem::take(&mut state.delta);
        if delta.overflow {
            delta.dirs.extend(state.paths.keys().cloned());
            delta.dirs.insert(PathBuf::new());
        }
        delta
    }

    // A burst pairs move cookies and records raw relative paths before any subscriber is woken.
    pub(crate) fn ingest(&self, bytes: &[u8]) {
        let mut state = self.state.lock().unwrap();
        let mut offset = 0;
        let mut moves = HashMap::new();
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
                state.delta.overflow = true;
                break;
            };
            let name = &bytes[offset + 16..end];
            let name = &name[..name
                .iter()
                .position(|&byte| byte == 0)
                .unwrap_or(name.len())];
            offset = end;
            if mask & OVERFLOW != 0 {
                state.delta.overflow = true;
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
            }
            if mask & (IGNORED | UNMOUNT) != 0 {
                state.dirs.remove(&wd);
                state.paths.remove(&rel);
                if rel.as_os_str().is_empty() || mask & UNMOUNT != 0 {
                    state.delta.failed = true;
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
                }
                continue;
            }
            if !self.hidden && name.first() == Some(&b'.') {
                // .hidden changes sibling visibility, so its directory must be re-read.
                if name == crate::backend::scan::dot_hidden::NAME.as_bytes() {
                    state.delta.dirs.insert(rel);
                }
                continue;
            }
            state.delta.dirs.insert(rel.clone());
            if mask & ISDIR != 0 && mask & (0x100 | 0x200 | MOVED_FROM | MOVED_TO) != 0 {
                state
                    .delta
                    .resets
                    .insert(rel.join(std::ffi::OsStr::from_bytes(name)));
            }
            if mask & (MOVED_FROM | MOVED_TO) != 0 {
                if cookie != 0 && mask & MOVED_FROM != 0 {
                    moves.insert(cookie, rel);
                }
                if cookie != 0 && mask & MOVED_TO != 0 {
                    if let Some(from) = moves.remove(&cookie) {
                        state.delta.dirs.insert(from);
                    }
                }
            }
        }
        if offset != bytes.len() {
            state.delta.overflow = true;
        }
        if !state.delta.dirs.is_empty() || state.delta.failed || state.delta.overflow {
            self.signal(&mut state);
        }
    }

    pub(crate) fn failed(&self) {
        let mut state = self.state.lock().unwrap();
        state.delta.failed = true;
        self.signal(&mut state);
    }
}
