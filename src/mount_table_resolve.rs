use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Component, Path, PathBuf};

// Linux MAXSYMLINKS bounds the number of links followed in one lookup.
const MAX_LINK_HOPS: usize = 40;

pub fn is_autofs(kind: &str) -> bool {
    matches!(kind, "autofs" | "autofs4")
}

/// What remains ahead of the current component in the walk, up to the first `..`.
pub struct Ahead<'a> {
    at: &'a Path,
    rest: Rest<'a>,
}

enum Rest<'a> {
    Full(&'a Path),
    Todo(&'a [OsString]),
}

impl<'a> Ahead<'a> {
    pub fn full(path: &'a Path) -> Self {
        Self {
            at: path,
            rest: Rest::Full(path),
        }
    }

    fn todo(at: &'a Path, todo: &'a [OsString]) -> Self {
        Self {
            at,
            rest: Rest::Todo(todo),
        }
    }

    /// The path formed by `at` followed by the normal components remaining before any `..`.
    pub fn normal_path(&self) -> Cow<'a, Path> {
        match self.rest {
            Rest::Full(path) => Cow::Borrowed(path),
            Rest::Todo(todo) => {
                let mut out = self.at.to_path_buf();
                for part in todo.iter().rev() {
                    if part == OsStr::new("..") {
                        break;
                    }
                    out.push(part);
                }
                Cow::Owned(out)
            }
        }
    }
}

fn has_parent_dir(path: &Path) -> bool {
    path.components().any(|c| matches!(c, Component::ParentDir))
}

fn push_parts(mut todo: Vec<OsString>, path: &Path, strict: bool) -> Vec<OsString> {
    let start = todo.len();
    for component in path.components() {
        match component {
            Component::Normal(name) => todo.push(name.to_os_string()),
            Component::ParentDir => todo.push(OsString::from("..")),
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    let spelled = path.as_os_str().as_encoded_bytes();
    if strict && (spelled.ends_with(b"/") || spelled.ends_with(b"/.")) {
        todo.push(OsString::from("."));
    }
    todo[start..].reverse();
    todo
}

/// Follow symlinks from root down, stopping before any mount boundary `stop` names.
pub fn resolve_to_mount<'a>(
    path: &'a Path,
    stop: impl Fn(&Path, &Ahead<'_>) -> bool,
    mut read_link: impl FnMut(&Path) -> io::Result<PathBuf>,
) -> Cow<'a, Path> {
    if !path.is_absolute() || path == Path::new("/") {
        return Cow::Borrowed(path);
    }
    if !has_parent_dir(path) {
        let full = Ahead::full(path);
        if stop(path, &full) {
            return Cow::Borrowed(path);
        }
        let mut at = PathBuf::with_capacity(path.as_os_str().len());
        at.push("/");
        let mut iter = path.components();
        while let Some(comp) = iter.next() {
            let Component::Normal(name) = comp else {
                continue;
            };
            at.push(name);
            if stop(&at, &full) {
                return Cow::Borrowed(path);
            }
            match read_link(&at) {
                Ok(target) => {
                    let mut todo = push_parts(Vec::new(), iter.as_path(), false);
                    if target.is_absolute() {
                        at.clear();
                        at.push("/");
                    } else {
                        at.pop();
                    }
                    todo = push_parts(todo, &target, false);
                    return match walk_from(at, todo, 1, false, stop, read_link) {
                        Some(resolved) => Cow::Owned(resolved),
                        None => Cow::Borrowed(path),
                    };
                }
                Err(err) if err.kind() == io::ErrorKind::InvalidInput => {}
                Err(_) => return Cow::Borrowed(path),
            }
        }
        return Cow::Borrowed(path);
    }
    let todo = push_parts(Vec::new(), path, false);
    match walk_from(PathBuf::from("/"), todo, 0, false, stop, read_link) {
        Some(resolved) => Cow::Owned(resolved),
        None => Cow::Borrowed(path),
    }
}

/// Follow symlinks from root down, stopping at `stop`, and returning `None` if a component fails to resolve.
pub fn resolve_existing_to_mount(
    path: &Path,
    stop: impl Fn(&Path, &Ahead<'_>) -> bool,
    read_link: impl FnMut(&Path) -> io::Result<PathBuf>,
) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let todo = push_parts(Vec::new(), path, true);
    walk_from(PathBuf::from("/"), todo, 0, true, stop, read_link)
}

/// Resolve one relative tail starting from an already-resolved local prefix.
pub fn resolve_under_mount(
    base: &Path,
    tail: &Path,
    stop: impl Fn(&Path, &Ahead<'_>) -> bool,
    read_link: impl FnMut(&Path) -> io::Result<PathBuf>,
) -> PathBuf {
    let todo = push_parts(Vec::new(), tail, false);
    walk_from(base.to_path_buf(), todo, 0, false, stop, read_link)
        .unwrap_or_else(|| base.join(tail))
}

fn walk_from(
    mut at: PathBuf,
    mut todo: Vec<OsString>,
    mut hops: usize,
    strict: bool,
    stop: impl Fn(&Path, &Ahead<'_>) -> bool,
    mut read_link: impl FnMut(&Path) -> io::Result<PathBuf>,
) -> Option<PathBuf> {
    let mut missing = false;
    while let Some(part) = todo.pop() {
        let parent = part == OsStr::new("..");
        let dot = parent || part == OsStr::new(".");
        if !dot {
            at.push(&part);
        }
        if (!dot || strict) && stop(&at, &Ahead::todo(&at, &todo)) {
            if dot {
                at.push(&part);
            }
            for rest in todo.into_iter().rev() {
                at.push(rest);
            }
            return Some(at);
        }
        if dot {
            if missing {
                return None;
            }
            // A dot, parent component, or trailing slash requires a directory.
            if strict
                && !matches!(read_link(&at.join(".")), Err(err) if err.kind() == io::ErrorKind::InvalidInput)
            {
                return None;
            }
            if parent {
                at.pop();
            }
            continue;
        }
        if missing {
            continue;
        }
        match read_link(&at) {
            Ok(target) => {
                hops += 1;
                if hops > MAX_LINK_HOPS {
                    return None;
                }
                if target.is_absolute() {
                    at.clear();
                    at.push("/");
                } else {
                    at.pop();
                }
                todo = push_parts(todo, &target, strict);
            }
            Err(err) if err.kind() == io::ErrorKind::InvalidInput => {}
            Err(_) if strict => return None,
            Err(_) => {
                missing = true;
            }
        }
    }
    Some(at)
}

fn inside_str(dir: &str, root: &str) -> bool {
    if dir.split('/').any(|part| part == "..") {
        return false;
    }
    dir == root
        || dir
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Pure lexical containment check without touching mountinfo or symlinks.
pub fn path_lexically_under(path: &str, volume: &str) -> bool {
    !volume.is_empty() && !path.is_empty() && inside_str(path, volume)
}

fn enclosing_mount<'a>(path: &Path, mounts: &'a [(PathBuf, String)]) -> Option<(usize, &'a str)> {
    let mut best: Option<(usize, &str)> = None;
    for (point, kind) in mounts {
        if !path.starts_with(point) {
            continue;
        }
        let depth = point.components().count();
        if best.is_none_or(|(old, _)| depth >= old) {
            best = Some((depth, kind.as_str()));
        }
    }
    best
}

fn stop_in_mounts(at: &Path, ahead: &Ahead<'_>, mounts: &[(PathBuf, String)]) -> bool {
    if crate::gvfs_paths::share(&at.to_string_lossy()).is_some() {
        return true;
    }
    let Some((depth, kind)) = enclosing_mount(at, mounts) else {
        return false;
    };
    if crate::backend::netfs::can_wedge(kind) {
        return true;
    }
    if !is_autofs(kind) {
        return false;
    }
    let candidate = ahead.normal_path();
    !enclosing_mount(&candidate, mounts).is_some_and(|(deeper, d_kind)| {
        deeper > depth && !crate::backend::netfs::can_wedge(d_kind) && !is_autofs(d_kind)
    })
}

/// Reusable volume containment matcher that reads mountinfo once and caches resolved parent folders.
#[derive(Default)]
pub struct VolumeLookup {
    mounts: OnceCell<Vec<(PathBuf, String)>>,
    parents: RefCell<HashMap<PathBuf, (PathBuf, bool)>>,
}

impl VolumeLookup {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn parse(mountinfo: &str) -> Self {
        let lookup = Self::default();
        let _ = lookup.mounts.set(parse_mounts(mountinfo));
        lookup
    }

    fn mounts(&self) -> &[(PathBuf, String)] {
        self.mounts.get_or_init(|| {
            let body = crate::mount_table::read().unwrap_or_default();
            parse_mounts(&body)
        })
    }

    pub fn contains(&self, path: &str, volume: &str) -> bool {
        if volume.is_empty() || path.is_empty() {
            return false;
        }
        if inside_str(path, volume) {
            return true;
        }
        let p = crate::bytename::view(path);
        let v = crate::bytename::view(volume);
        let (p, v) = (p.as_ref(), v.as_ref());
        if !p.is_absolute() || !v.is_absolute() {
            return false;
        }
        let mounts = self.mounts();
        if mounts.is_empty() {
            return false;
        }
        if let (Some(parent), Some(name)) = (p.parent(), p.file_name()) {
            let (resolved_parent, stopped) = self.resolve_parent(parent, mounts);
            if resolved_parent.starts_with(v) {
                return true;
            }
            if stopped {
                return resolved_parent.join(name).starts_with(v);
            }
            let stop =
                |next: &Path, ahead: &Ahead<'_>| next == v || stop_in_mounts(next, ahead, mounts);
            return resolve_under_mount(&resolved_parent, Path::new(name), stop, |at| {
                std::fs::read_link(at)
            })
            .starts_with(v);
        }
        let stop =
            |next: &Path, ahead: &Ahead<'_>| next == v || stop_in_mounts(next, ahead, mounts);
        resolve_to_mount(p, stop, |at| std::fs::read_link(at)).starts_with(v)
    }

    fn resolve_parent(&self, parent: &Path, mounts: &[(PathBuf, String)]) -> (PathBuf, bool) {
        if let Some(cached) = self.parents.borrow().get(parent) {
            return cached.clone();
        }
        let stop = |next: &Path, ahead: &Ahead<'_>| stop_in_mounts(next, ahead, mounts);
        let resolved = resolve_to_mount(parent, stop, |at| std::fs::read_link(at)).into_owned();
        let stopped = stop_in_mounts(&resolved, &Ahead::full(&resolved), mounts);
        self.parents
            .borrow_mut()
            .insert(parent.to_path_buf(), (resolved.clone(), stopped));
        (resolved, stopped)
    }
}

fn parse_mounts(mountinfo: &str) -> Vec<(PathBuf, String)> {
    super::entries(mountinfo)
        .map(|m| (m.point, m.kind.to_owned()))
        .collect()
}

/// Whether `path` reaches `volume` directly or through symlinks, without reading past remote or autofs mounts.
pub fn path_under_volume_in(path: &str, volume: &str, mountinfo: &str) -> bool {
    VolumeLookup::parse(mountinfo).contains(path, volume)
}

pub fn path_under_volume(path: &str, volume: &str) -> bool {
    VolumeLookup::new().contains(path, volume)
}
