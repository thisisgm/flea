// Go to folder suggestions: one backend jump ask per open, plus the recent history the ask names.
use super::{completion, model::Model, wire::{number, word, Wire}};
use crate::jsondoc::Json;
use flea::ui_logic_rail_places::recent;
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};

#[path = "jump_rank.rs"]
mod rank;
use rank::Entry;
#[path = "jump_anchor.rs"]
mod anchor;
pub use anchor::{resolve, Anchor};
#[path = "jump_draw.rs"]
mod draw;
pub use draw::draw;

const MAX_HISTORY_BYTES: u64 = 4 << 20;

// Where a suggestion comes from; the backend's three sources rank in this order when all else ties.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Places,
    Zoxide,
    Recent,
    Local,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub path: String,
    pub display: String,
    pub target: PathBuf,
    pub source: Source,
}

#[derive(Default)]
pub struct Jump {
    id: usize,
    provisional: Option<usize>,
    whole_wait: bool,
    whole_asked: bool,
    answered: bool,
    entries: Vec<Entry>,
    favourites: Vec<String>,
    recent: Vec<String>,
    recent_loaded: bool,
    recent_rx: Option<Receiver<Vec<String>>>,
    anchor: Option<Anchor>,
    pub suggestions: Vec<Suggestion>,
    pub cursor: Option<usize>,
}

pub fn open(m: &mut Model, wire: &mut Wire) -> io::Result<()> {
    if let Some(store) = &m.store {
        let (settings, unreadable) = store.read_checked();
        if !unreadable {
            m.completer.refresh_places(&settings);
        }
    }
    let favourites = m.completer.favourite_paths();
    m.jump.begin(favourites, wire)?;
    refresh(m);
    Ok(())
}

impl Jump {
    pub fn running(&self) -> bool {
        self.recent_rx.is_some()
    }

    fn begin(&mut self, favourites: Vec<String>, wire: &mut Wire) -> io::Result<()> {
        self.id += 1;
        self.provisional = None;
        self.whole_wait = false;
        self.whole_asked = false;
        self.answered = false;
        self.entries.clear();
        self.suggestions.clear();
        self.cursor = None;
        self.anchor = None;
        self.favourites = favourites;
        let id = self.id;
        if self.recent_loaded {
            self.send_jump(id, 0, wire)?;
        } else {
            self.provisional = Some(id);
            self.send_jump(id, 0, wire)?;
            if self.recent_rx.is_none() {
                self.start_recent();
            }
        }
        Ok(())
    }

    fn send_jump(&mut self, id: usize, ranking: usize, wire: &mut Wire) -> io::Result<()> {
        let favourites = Json::Arr(self.favourites.iter().map(String::as_str).map(word).collect());
        let recent = Json::Arr(self.recent.iter().map(String::as_str).map(word).collect());
        wire.send(vec![
            ("c", word("jump")),
            ("id", number(id)),
            ("ranking", number(ranking)),
            ("favourites", favourites),
            ("recent", recent),
        ])
    }

    fn ask_whole(&mut self, ranking: usize, wire: &mut Wire) -> io::Result<()> {
        self.id += 1;
        self.whole_asked = true;
        let id = self.id;
        self.send_jump(id, ranking, wire)
    }

    fn start_recent(&mut self) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let home = std::env::var("HOME").unwrap_or_default();
            let data = std::env::var("XDG_DATA_HOME").unwrap_or_default();
            let path = PathBuf::from(recent::history_path(&data, &home));
            let paths = match flea::userfile::read_text(&path, MAX_HISTORY_BYTES) {
                Ok(text) => {
                    let marks = recent::bookmarks(&text);
                    recent::entries(marks.iter().map(|(href, stamp)| (href.as_str(), stamp.as_str())))
                        .into_iter()
                        .map(|visit| visit.path)
                        .collect()
                }
                Err(_) => Vec::new(),
            };
            let _ = tx.send(paths);
        });
        self.recent_rx = Some(rx);
    }

    fn clear(&mut self) {
        self.id += 1;
        self.provisional = None;
        self.whole_wait = false;
        self.whole_asked = false;
        self.answered = false;
        self.entries.clear();
        self.suggestions.clear();
        self.cursor = None;
        self.anchor = None;
        self.recent_rx = None;
    }

    fn absorb(&mut self, value: &Json) {
        let home = home();
        let frecency: HashMap<&str, f64> = value
            .get("frecency")
            .and_then(Json::as_object)
            .map(|pairs| {
                pairs
                    .iter()
                    .filter_map(|(path, score)| Some((path.as_str(), score.as_f64()?)))
                    .collect()
            })
            .unwrap_or_default();
        self.entries.clear();
        for (source, key) in [(Source::Places, "favourites"), (Source::Zoxide, "zoxide"), (Source::Recent, "recent")] {
            let rows = value.get(key).and_then(Json::as_array).unwrap_or(&[]);
            for (at, item) in rows.iter().enumerate() {
                let Some(path) = item.as_str() else { continue };
                if flea::bytename::is_refused(path) {
                    continue;
                }
                let decoded = flea::bytename::display(path).into_owned();
                let text = shorten(&decoded, &home);
                self.entries.push(Entry {
                    path: decoded,
                    text,
                    target: flea::bytename::exact(path),
                    source,
                    at,
                    frecency: frecency.get(path).copied().unwrap_or(0.0),
                });
            }
        }
        self.answered = true;
    }

    pub fn refresh(&mut self, value: &str, current: &Path, ghost: &str, keep: bool) {
        let previous = if keep { self.chosen().map(|suggestion| suggestion.target.clone()) } else { None };
        self.suggestions.clear();
        self.cursor = None;
        self.fill(value, current, ghost);
        if let Some(target) = previous {
            self.cursor = self.suggestions.iter().position(|suggestion| suggestion.target == target);
        }
    }

    fn fill(&mut self, value: &str, current: &Path, ghost: &str) {
        let home = home();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        if !ghost.is_empty() {
            let target = self.resolve(ghost, current);
            // A completion that does not continue the typed text answered a Places label instead.
            let source = if ghost.starts_with(value) { Source::Local } else { Source::Places };
            let row = Suggestion { path: ghost.to_owned(), display: shorten(ghost, &home), target, source };
            rank::push(&mut self.suggestions, row, &mut seen);
        }
        let query = value.trim();
        let path_like = query.contains('/') || query.starts_with('~') || matches!(query, "." | "..");
        if path_like || self.entries.is_empty() {
            return;
        }
        rank::rows(&self.entries, query, &mut self.suggestions, &mut seen);
    }

    pub fn step(&mut self, delta: isize) -> bool {
        let count = self.suggestions.len();
        if count == 0 {
            self.cursor = None;
            return false;
        }
        let next = match self.cursor {
            None if delta > 0 => 0,
            None => count - 1,
            Some(at) => (at as isize + delta).clamp(0, count as isize - 1) as usize,
        };
        let moved = self.cursor != Some(next);
        self.cursor = Some(next);
        moved
    }

    pub fn chosen(&self) -> Option<&Suggestion> {
        self.cursor.and_then(|at| self.suggestions.get(at))
    }
}

pub fn refresh(m: &mut Model) {
    let Some(editor) = m.editor.as_ref().filter(|editor| editor.kind == "path") else {
        return;
    };
    let (value, current) = (editor.value.clone(), editor.path.clone());
    let completion = m.completion.clone();
    m.jump.refresh(&value, &current, &completion, true);
}

pub fn receive(m: &mut Model, value: &Json, wire: &mut Wire) -> io::Result<()> {
    if !m.editor.as_ref().is_some_and(|editor| editor.kind == "path") {
        return Ok(());
    }
    let Some(id) = value.get("id").and_then(Json::as_f64).filter(|id| *id >= 1.0).map(|id| id as usize) else {
        return Ok(());
    };
    let provisional = m.jump.provisional == Some(id);
    if id != m.jump.id && !provisional {
        return Ok(());
    }
    m.jump.absorb(value);
    if provisional {
        m.jump.provisional = None;
        if m.jump.whole_wait {
            m.jump.whole_wait = false;
            m.jump.ask_whole(id, wire)?;
        }
    }
    refresh(m);
    Ok(())
}

pub fn poll(m: &mut Model, wire: &mut Wire) -> io::Result<()> {
    let Some(rx) = &m.jump.recent_rx else {
        return Ok(());
    };
    let paths = match rx.try_recv() {
        Ok(paths) => paths,
        Err(TryRecvError::Empty) => return Ok(()),
        Err(TryRecvError::Disconnected) => Vec::new(),
    };
    m.jump.recent_rx = None;
    m.jump.recent = paths;
    m.jump.recent_loaded = true;
    let editing = m.editor.as_ref().is_some_and(|editor| editor.kind == "path");
    if !editing {
        return Ok(());
    }
    if m.jump.provisional.is_some() {
        m.jump.whole_wait = true;
    } else if !m.jump.whole_asked && m.jump.answered {
        let ranking = m.jump.id;
        m.jump.ask_whole(ranking, wire)?;
    }
    refresh(m);
    Ok(())
}

pub fn close(m: &mut Model) {
    m.jump.clear();
    m.completion.clear();
    m.completer.cancel();
}

fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

// Every row names its folder one way: home as ~ and no trailing slash. Sample input: "/home/gm/Work/" is "~/Work", "/" stays "/".
fn shorten(path: &str, home: &str) -> String {
    let path = path.strip_suffix('/').filter(|rest| !rest.is_empty()).unwrap_or(path);
    if home.is_empty() {
        return path.to_owned();
    }
    if path == home {
        return "~".to_owned();
    }
    match path.strip_prefix(home).and_then(|rest| rest.strip_prefix('/')) {
        Some(rest) => format!("~/{rest}"),
        None => path.to_owned(),
    }
}

#[cfg(test)]
#[path = "jump_tests.rs"]
mod tests;
