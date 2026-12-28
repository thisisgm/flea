//! Git status (`gitstatus`, `gitrows`, `gitchanges`) from the user's own `git`, which only runs inside a
//! repository.
use super::platform::{Os, Platform};
use super::wire::{flag, number, text};
use crate::json::escape;
use crate::jsondoc::Json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const MAX_WINDOW: usize = 400;

#[derive(Clone)]
struct GitChange {
    rel_path: String,
    status: char,
    original: String,
}

struct GitSnapshot {
    root_win: PathBuf,
    root_flea: String,
    branch: String,
    changes: Vec<GitChange>,
    by_rel_lower: BTreeMap<String, char>,
    dirty_dirs_lower: BTreeSet<String>,
}

impl GitSnapshot {
    fn label(&self) -> String {
        format!("{} · {} changed", self.branch, self.changes.len())
    }
}

#[derive(Default)]
pub struct GitState {
    enabled: bool,
    path_flea: String,
    snapshot: Option<GitSnapshot>,
}

impl GitState {
    pub fn handle(&mut self, cmd: &str, doc: &Json) -> String {
        let id = number(doc, "id").unwrap_or(0);
        let path = text(doc, "path").unwrap_or("");
        match cmd {
            "gitstatus" => self.handle_status(id, path, doc),
            "gitrows" => self.handle_rows(id, path, doc),
            "gitchanges" => self.handle_changes(id, path, doc),
            _ => format!(
                r#"{{"t":"gitstatus","id":{id},"path":"{}","ok":false,"error":"Unknown git command."}}"#,
                escape(path)
            ),
        }
    }

    fn handle_status(&mut self, id: u64, path: &str, doc: &Json) -> String {
        let enabled = flag(doc, "enabled").unwrap_or(false);
        if !enabled {
            self.enabled = false;
            self.path_flea.clear();
            self.snapshot = None;
            return format!(
                r#"{{"t":"gitstatus","id":{id},"path":"{}","ok":true,"enabled":false,"root":"","branch":"","label":"","changed":0}}"#,
                escape(path)
            );
        }
        let refresh = flag(doc, "refresh").unwrap_or(false);
        if refresh || !self.enabled || !self.path_flea.eq_ignore_ascii_case(path) {
            self.enabled = true;
            self.path_flea = path.to_string();
            self.snapshot = Os::to_native(path)
                .and_then(|dir| discover_repo_root(&dir))
                .and_then(|root| run_git_status(&root));
        }

        if let Some(snap) = &self.snapshot {
            format!(
                r#"{{"t":"gitstatus","id":{id},"path":"{}","ok":true,"enabled":true,"root":"{}","branch":"{}","label":"{}","changed":{}}}"#,
                escape(path),
                escape(&snap.root_flea),
                escape(&snap.branch),
                escape(&snap.label()),
                snap.changes.len()
            )
        } else {
            format!(
                r#"{{"t":"gitstatus","id":{id},"path":"{}","ok":true,"enabled":true,"root":"","branch":"","label":"","changed":0}}"#,
                escape(path)
            )
        }
    }

    fn handle_rows(&self, id: u64, path: &str, doc: &Json) -> String {
        let Some(snap) = &self.snapshot else {
            return format!(
                r#"{{"t":"gitrows","id":{id},"path":"{}","ok":false,"error":"Git status is unavailable for this directory."}}"#,
                escape(path)
            );
        };
        let mut marks = Vec::new();
        if let Some(Json::Arr(arr)) = doc.get("paths") {
            for item in arr.iter().take(MAX_WINDOW) {
                let Some(flea_p) = item.as_str() else {
                    continue;
                };
                let (status, folder) = Os::to_native(flea_p)
                    .and_then(|wp| wp.strip_prefix(&snap.root_win).ok().map(Path::to_path_buf))
                    .map(|rel| {
                        let key = rel
                            .to_string_lossy()
                            .replace('\\', "/")
                            .to_ascii_lowercase();
                        let st = snap.by_rel_lower.get(&key).copied();
                        let dirty_dir = snap.dirty_dirs_lower.contains(&key);
                        (st, dirty_dir)
                    })
                    .unwrap_or((None, false));
                let st_str = status.map(|c| c.to_string()).unwrap_or_default();
                marks.push(format!(
                    r#"{{"path":"{}","status":"{}","folder":{folder}}}"#,
                    escape(flea_p),
                    escape(&st_str)
                ));
            }
        }
        format!(
            r#"{{"t":"gitrows","id":{id},"path":"{}","ok":true,"marks":[{}]}}"#,
            escape(path),
            marks.join(",")
        )
    }

    fn handle_changes(&self, id: u64, path: &str, doc: &Json) -> String {
        let Some(snap) = &self.snapshot else {
            return format!(
                r#"{{"t":"gitchanges","id":{id},"path":"{}","ok":false,"error":"Git status is unavailable for this directory."}}"#,
                escape(path)
            );
        };
        let total = snap.changes.len();
        let start = (number(doc, "start").unwrap_or(0) as usize).min(total);
        let count = (number(doc, "count").unwrap_or(MAX_WINDOW as u64) as usize).min(MAX_WINDOW);
        let entries: Vec<String> = snap
            .changes
            .iter()
            .skip(start)
            .take(count)
            .map(|c| {
                format!(
                    r#"{{"path":"{}","status":"{}","original":"{}","deleted":{}}}"#,
                    escape(&c.rel_path),
                    c.status,
                    escape(&c.original),
                    c.status == 'D'
                )
            })
            .collect();
        format!(
            r#"{{"t":"gitchanges","id":{id},"path":"{}","ok":true,"root":"{}","label":"{}","total":{total},"start":{start},"entries":[{}]}}"#,
            escape(path),
            escape(&snap.root_flea),
            escape(&snap.label()),
            entries.join(",")
        )
    }
}

fn discover_repo_root(dir: &Path) -> Option<PathBuf> {
    let mut cur = dir;
    loop {
        if cur.join(".git").exists() {
            return Some(cur.to_path_buf());
        }
        cur = cur.parent()?;
    }
}

fn run_git_status(root: &Path) -> Option<GitSnapshot> {
    let git = Os::find_program("git")?;
    // A status read must not take the index lock from a git command the user is running.
    let output = Os::quiet(git)
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(root)
        .args([
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=normal",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let mut branch = String::from("HEAD");
    let mut changes = Vec::new();
    let mut by_rel_lower = BTreeMap::new();
    let mut dirty_dirs_lower = BTreeSet::new();

    let mut records = output.stdout.split(|&b| b == 0).peekable();
    while let Some(rec) = records.next() {
        if rec.is_empty() {
            continue;
        }
        if let Some(rest) = rec.strip_prefix(b"# branch.head ") {
            let b = String::from_utf8_lossy(rest).trim().to_string();
            branch = if b == "(detached)" {
                "detached".into()
            } else {
                b
            };
            continue;
        }
        if rec.starts_with(b"# ") || rec.starts_with(b"! ") {
            continue;
        }
        if let Some(rest) = rec.strip_prefix(b"? ") {
            let rel = String::from_utf8_lossy(rest)
                .trim_end_matches('/')
                .to_string();
            record_change(
                &mut changes,
                &mut by_rel_lower,
                &mut dirty_dirs_lower,
                rel,
                '?',
                String::new(),
            );
            continue;
        }
        if rec.starts_with(b"1 ") || rec.starts_with(b"2 ") || rec.starts_with(b"u ") {
            let tag = rec[0];
            let fields_before_path = match tag {
                b'1' => 8,
                b'2' => 9,
                _ => 10,
            };
            let s = String::from_utf8_lossy(rec);
            let mut parts = s.splitn(fields_before_path + 1, ' ');
            let _ = parts.next();
            let xy = parts.next().unwrap_or("..");
            for _ in 2..fields_before_path {
                let _ = parts.next();
            }
            let Some(path_part) = parts.next() else {
                continue;
            };
            let original = if tag == b'2' {
                records
                    .next()
                    .map(|r| String::from_utf8_lossy(r).into_owned())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let status = pick_status_char(xy, tag == b'u');
            record_change(
                &mut changes,
                &mut by_rel_lower,
                &mut dirty_dirs_lower,
                path_part.trim_end_matches('/').to_string(),
                status,
                original,
            );
        }
    }

    Some(GitSnapshot {
        root_win: root.to_path_buf(),
        root_flea: Os::to_wire(root),
        branch,
        changes,
        by_rel_lower,
        dirty_dirs_lower,
    })
}

fn pick_status_char(xy: &str, unmerged: bool) -> char {
    if unmerged {
        return 'U';
    }
    let bytes = xy.as_bytes();
    let x = bytes.first().copied().unwrap_or(b'.') as char;
    let y = bytes.get(1).copied().unwrap_or(b'.') as char;
    if y != '.' {
        y
    } else if x != '.' {
        x
    } else {
        'M'
    }
}

fn record_change(
    changes: &mut Vec<GitChange>,
    by_rel_lower: &mut BTreeMap<String, char>,
    dirty_dirs_lower: &mut BTreeSet<String>,
    rel_path: String,
    status: char,
    original: String,
) {
    let lower = rel_path.to_ascii_lowercase();
    by_rel_lower.insert(lower.clone(), status);
    let mut slice = lower.as_str();
    while let Some(pos) = slice.rfind('/') {
        slice = &slice[..pos];
        if !dirty_dirs_lower.insert(slice.to_string()) {
            break;
        }
    }
    changes.push(GitChange {
        rel_path,
        status,
        original,
    });
}
