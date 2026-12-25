use super::{
    probe::{bounded, ActiveProbe, TimedOut},
    Duration, Path, PathBuf, ProbeKey,
};
use crate::backend::mountinfo;
use std::{
    collections::VecDeque,
    io,
    path::Component,
    sync::{Arc, OnceLock},
};

const MAX_LINK_HOPS: usize = 8;

pub(super) fn remote_key(path: &Path, body: &str) -> Option<ProbeKey> {
    if let Some(root) = crate::backend::extclass::gvfs_root(path) {
        return Some(ProbeKey::Mount(root));
    }
    if crate::backend::extclass::gvfs_class(path).is_some() {
        return Some(ProbeKey::Mount(PathBuf::from("/")));
    }
    let spelled = crate::backend::opsreq::destdir::spelled(path);
    mountinfo::mount_entry_raw(&spelled, body)
        .filter(|e| crate::backend::netfs::can_wedge(&e.fstype))
        .map(|e| ProbeKey::Mount(e.mount))
}

fn mount_container(path: &Path, mount: Option<&Path>) -> bool {
    matches!(path.to_str(), Some("/" | "/mnt" | "/media" | "/run/media"))
        || (mount != Some(path)
            && matches!(
                path.parent().and_then(Path::to_str),
                Some("/media" | "/run/media")
            ))
}

pub(super) fn local_key(path: &Path, body: &str) -> ProbeKey {
    let spelled = crate::backend::opsreq::destdir::spelled(path);
    let mount = mountinfo::mount_entry_raw(&spelled, body).map(|entry| entry.mount);
    let dir = match path.parent() {
        _ if mount.as_deref() == Some(path) => path,
        Some(parent) if parent.as_os_str().is_empty() => Path::new("."),
        Some(parent) if mount_container(parent, mount.as_deref()) => path,
        Some(parent) => parent,
        None => path,
    };
    ProbeKey::Local(dir.to_owned())
}

pub(super) fn classify(
    path: PathBuf,
    key: ProbeKey,
    body: Arc<str>,
    deadline: Duration,
    read_link: impl Fn(&Path) -> io::Result<PathBuf> + Send + 'static,
) -> Option<ProbeKey> {
    bounded(key, deadline, move |active| {
        walk(&path, &body, active, &read_link)
    })
}

pub(in crate::backend) fn resolve_key(
    path: PathBuf,
    body: Arc<str>,
    deadline: Duration,
) -> Option<ProbeKey> {
    remote_key(&path, &body).or_else(|| {
        let key = local_key(&path, &body);
        classify(path, key, body, deadline, |part| std::fs::read_link(part))
    })
}

fn apply_component(resolved: &mut PathBuf, part: Component<'_>) -> bool {
    match part {
        Component::RootDir => {
            resolved.clear();
            resolved.push(part);
        }
        Component::CurDir => {}
        Component::ParentDir => match resolved.components().next_back() {
            Some(Component::Normal(_)) => {
                resolved.pop();
            }
            Some(Component::RootDir) => {}
            _ => resolved.push(part),
        },
        Component::Normal(_) => resolved.push(part),
        Component::Prefix(_) => return false,
    }
    true
}

fn walk(
    path: &Path,
    body: &str,
    active: &mut ActiveProbe,
    read_link: &impl Fn(&Path) -> io::Result<PathBuf>,
) -> Result<Option<ProbeKey>, TimedOut> {
    // Retain link targets so queued components borrow them without copying the suffix.
    let targets = [const { OnceLock::new() }; MAX_LINK_HOPS];
    let mut resolved = PathBuf::new();
    let mut pending: VecDeque<_> = path.components().collect();
    let mut hops = 0;
    while let Some(part) = pending.pop_front() {
        active.check_deadline()?;
        if !apply_component(&mut resolved, part) {
            return Ok(None);
        }
        if !matches!(part, Component::Normal(_)) {
            continue;
        }
        if let Some(key) = remote_key(&resolved, body) {
            return Ok(Some(key));
        }
        if hops > 0 && !active.redirect(local_key(&resolved, body))? {
            return Ok(None);
        }
        if let Ok(target) = read_link(&resolved) {
            active.check_deadline()?;
            resolved.pop();
            let Some(storage) = targets.get(hops) else {
                for part in target.components().chain(pending) {
                    if !apply_component(&mut resolved, part) {
                        return Ok(None);
                    }
                    if matches!(part, Component::Normal(_))
                        && let Some(key) = remote_key(&resolved, body) {
                            return Ok(Some(key));
                        }
                }
                return Ok(Some(ProbeKey::Isolated(resolved)));
            };
            hops += 1;
            for part in storage.get_or_init(|| target).components().rev() {
                pending.push_front(part);
            }
        }
    }
    active.check_deadline()?;
    Ok(Some(local_key(&resolved, body)))
}
