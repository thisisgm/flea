use super::jump::{resolve, Anchor};
use crate::jsondoc::Json;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
    Arc,
};

pub struct Completion {
    places: Vec<(String, String)>,
    favourites: Vec<String>,
    home: PathBuf,
    pending: Option<(String, PathBuf)>,
    running: Option<(Arc<AtomicBool>, Receiver<String>)>,
}
impl Completion {
    pub fn new(settings: &Json) -> Self {
        Self::at(settings, PathBuf::from(std::env::var("HOME").unwrap_or_default()))
    }
    pub(super) fn at(settings: &Json, home: PathBuf) -> Self {
        Self {
            places: places(settings, &home),
            favourites: favourites(settings, &home),
            home,
            pending: None,
            running: None,
        }
    }
    pub fn running(&self) -> bool {
        self.running.is_some()
    }
    pub fn favourite_paths(&self) -> Vec<String> {
        self.favourites.clone()
    }
    pub(super) fn refresh_places(&mut self, settings: &Json) {
        self.places = places(settings, &self.home);
        self.favourites = favourites(settings, &self.home);
    }
    pub fn request(&mut self, value: &str, current: &Path, anchor: Option<&Anchor>) -> String {
        if let Some((cancel, _)) = &self.running {
            cancel.store(true, Ordering::Relaxed);
        }
        self.pending = None;
        if value.is_empty() {
            return String::new();
        }
        if value == "~" {
            return "~/".into();
        }
        if value == "." || value == ".." {
            return format!("{}/", value);
        }
        // A place is known by its text alone, so it cannot answer for a folder whose text names another one.
        match anchor.and_then(|anchor| anchor.rest(value)) {
            Some("") => return format!("{value}/"),
            Some(_) => {}
            None => {
                if let Some(path) = place(value, &self.places) {
                    return path;
                }
            }
        }
        self.pending = Some((value.into(), resolve(value, anchor, &self.home, current)));
        self.start();
        String::new()
    }
    fn start(&mut self) {
        if self.running.is_some() {
            return;
        }
        let Some((value, named)) = self.pending.take() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let stopped = cancel.clone();
        let (tx, result) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(directory(&value, &named, &stopped));
        });
        self.running = Some((cancel, result));
    }
    pub fn cancel(&mut self) {
        if let Some((cancel, _)) = self.running.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.pending = None;
    }
    pub fn poll(&mut self) -> Option<String> {
        let (cancel, receiver) = self.running.as_ref()?;
        let value = match receiver.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => String::new(),
        };
        let accepted = !cancel.load(Ordering::Relaxed);
        self.running = None;
        self.start();
        accepted.then_some(value)
    }
}
impl Drop for Completion {
    fn drop(&mut self) {
        if let Some((cancel, _)) = &self.running {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

// A finished completion replaces the ghost the Go to field draws after its caret.
pub fn land(model: &mut super::model::Model) {
    let Some(completion) = model.completer.poll() else {
        return;
    };
    if completion == model.completion {
        return;
    }
    model.completion = completion;
    super::jump::refresh(model);
}
pub fn expand(value: &str, home: &Path, current: &Path) -> PathBuf {
    if value == "~" {
        home.into()
    } else if let Some(tail) = value.strip_prefix("~/") {
        home.join(tail)
    } else {
        current.join(value)
    }
}

// Go to opens the folder its words name: . and .. resolve against the typed path and a trailing slash goes, so Parent then goes up.
// Sample input: "/w/a/.." is "/w", "/w/a/./b/" is "/w/a/b", "/.." is "/".
pub fn lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

// A favourite may be saved as ~ or ~/Projects; the backend checks only absolute paths, and with no home there is none.
fn favourites(settings: &Json, home: &Path) -> Vec<String> {
    settings
        .get("places")
        .and_then(|places| places.get("favourites"))
        .and_then(Json::as_array)
        .map(|records| {
            records
                .iter()
                .filter_map(|record| record.get("path").and_then(Json::as_str))
                .map(|path| expand(path, home, Path::new("")))
                .filter(|path| path.is_absolute())
                .filter_map(|path| path.into_os_string().into_string().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn places(settings: &Json, home: &Path) -> Vec<(String, String)> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let dirs = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let mut places = vec![("Home".into(), home.to_string_lossy().into_owned())];
    // Sample input: XDG_DOWNLOAD_DIR="$HOME/Downloads"; this file is data, never shell code.
    for line in dirs.lines() {
        let Some((key, path)) = line.trim().split_once('=') else {
            continue;
        };
        if !key.starts_with("XDG_") || !key.ends_with("_DIR") {
            continue;
        }
        let Some(path) = path
            .trim()
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
        else {
            continue;
        };
        let path = path.replace("$HOME", &home.to_string_lossy());
        if Path::new(&path).is_absolute() {
            places.push((
                Path::new(&path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                path,
            ));
        }
    }
    if let Some(records) = settings
        .get("places")
        .and_then(|p| p.get("favourites"))
        .and_then(Json::as_array)
    {
        for record in records {
            let label = record.get("label").and_then(Json::as_str).unwrap_or("");
            let path = record.get("path").and_then(Json::as_str).unwrap_or("");
            if !label.is_empty() && (path.starts_with('/') || path == "~" || path.starts_with("~/"))
            {
                places.push((label.into(), path.into()));
            }
        }
    }
    places
}

fn place(value: &str, places: &[(String, String)]) -> Option<String> {
    for (label, path) in places {
        if label.to_lowercase().starts_with(&value.to_lowercase()) || path.starts_with(value) {
            return Some(path.clone());
        }
    }
    None
}
// named is the path the typed value stands for; the answer continues the value as it is typed.
fn directory(value: &str, named: &Path, cancel: &AtomicBool) -> String {
    if cancel.load(Ordering::Relaxed) {
        return String::new();
    }
    let (parent, prefix) = if value.ends_with('/') {
        (named, "")
    } else {
        (
            named.parent().unwrap_or(named),
            named.file_name().and_then(|n| n.to_str()).unwrap_or(""),
        )
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return String::new();
    };
    let mut first: Option<String> = None;
    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            return String::new();
        }
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with(prefix)
            && first.as_ref().is_none_or(|held| name < *held)
            && entry.file_type().is_ok_and(|t| t.is_dir())
        {
            first = Some(name);
        }
    }
    let Some(name) = first else {
        return String::new();
    };
    format!("{}{}/", &value[..value.len() - prefix.len()], name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn go_to_resolves_dot_dot_and_drops_a_trailing_slash() {
        for (typed, opened) in [
            ("/w/a/..", "/w"),
            ("/w/a/./b/", "/w/a/b"),
            ("/..", "/"),
            ("/w/a/", "/w/a"),
            ("/w/../../x", "/x"),
        ] {
            assert_eq!(lexical(Path::new(typed)), PathBuf::from(opened), "{typed}");
        }
        assert_eq!(
            lexical(&expand("..", Path::new("/home"), Path::new("/w/a"))),
            PathBuf::from("/w")
        );
        assert_eq!(
            lexical(&expand("", Path::new("/home"), Path::new("/w/a"))),
            PathBuf::from("/w/a"),
            "an empty Go to reopens the folder as it is spelled"
        );
    }

    #[test]
    fn completion_follows_prefix_without_importing_or_rewriting_places() {
        let root = TestDir::new("tui-completion");
        std::fs::create_dir(root.join("Documents")).unwrap();
        std::fs::create_dir(root.join("Downloads")).unwrap();
        root.file("Door.txt", "not a directory");
        let cancel = AtomicBool::new(false);
        let read = |value: &str| directory(value, &root.join(value), &cancel);
        assert_eq!(read("Do"), "Documents/");
        assert_eq!(read("Dow"), "Downloads/");
        assert_eq!(read("missing/"), "");
        assert_eq!(
            expand("~/Documents", root.path(), Path::new("/")),
            root.join("Documents")
        );
        assert_eq!(
            place("w", &[("Work".into(), "/data/work".into())]),
            Some("/data/work".into())
        );
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(read("Do"), "");
    }
    #[test]
    fn home_relative_favourites_reach_the_jump_ask_as_absolute_paths() {
        let settings = crate::jsondoc::parse(
            r#"{"places":{"favourites":[{"path":"~/Projects"},{"path":"~"},{"path":"/srv/a"},{"path":"Work"},{"path":"~gm/x"}]}}"#,
        )
        .unwrap();
        let asked = |home: &str| Completion::at(&settings, home.into()).favourite_paths();
        assert_eq!(asked("/home/test"), ["/home/test/Projects", "/home/test", "/srv/a"]);
        assert_eq!(asked(""), ["/srv/a"], "no home names no home-relative folder");
        assert_eq!(asked("home/test"), ["/srv/a"]);
    }
    #[test]
    fn a_replaced_completion_cannot_land_on_the_new_query() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, receiver) = mpsc::channel();
        let mut completion = Completion {
            places: vec![("Home".into(), "/home/test".into())],
            favourites: Vec::new(),
            home: "/home/test".into(),
            pending: None,
            running: Some((cancel.clone(), receiver)),
        };
        assert_eq!(
            completion.request("Home", Path::new("/fixture"), None),
            "/home/test"
        );
        assert!(cancel.load(Ordering::Relaxed));
        tx.send("old-directory/".into()).unwrap();
        assert!(completion.poll().is_none());
        assert!(completion.running.is_none());
    }
}
