//! Plugin-contributed menu rows, behind the narrowest join seam: at BASE the plugin producer is not merged, so this module defines the plain-data shape the join fills in (one row per contributed action, already limited to enabled and healthy plugins; a disabled or failed plugin contributes nothing, never an empty or broken row).

use std::cell::OnceCell;
use std::path::{Component, Path, PathBuf};

/// One `menu-action` contribution the join read off an enabled, started plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contribution {
    pub plugin: String,
    pub action: String,
    pub label: String,
    pub glyph: String,
    // File menu, background menu, or both; the only menus contributions land in.
    pub menus: Vec<Menu>,
    // The block's `when`: the row shows only while every selected item matches it.
    pub when: When,
}

/// The `when` block of one `menu-action` item (`design-hig/specs/plugins-guide/reference.md`, menu-action).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct When {
    // MIME globs every selected item must match; empty means no kind limit.
    pub mime: Vec<String>,
    // The smallest and largest selection the row shows for; None is no cap.
    pub min_items: usize,
    pub max_items: Option<usize>,
    // Whether a folder may be among the selection; false keeps files only.
    pub folders: bool,
    // A present condition with no resolved roots matches nothing.
    pub under: Option<Vec<PathBuf>>,
}

/// One selected path with the host's captured path, MIME kind and folder flag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: String,
    pub mime: String,
    pub folder: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    File,
    Background,
}

impl Menu {
    pub fn word(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Background => "background",
        }
    }
}

// One glob over one kind, `*` for a run and `?` for one byte, the same linear shape `src/backend/actionmanifest.rs` matches manifest MIME globs with.
pub fn mime_match(pattern: &str, value: &str) -> bool {
    let (p, v) = (pattern.as_bytes(), value.as_bytes());
    let (mut pi, mut vi, mut star, mut retry) = (0, 0, None, 0);
    while vi < v.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == v[vi]) {
            pi += 1;
            vi += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            pi += 1;
            retry = vi;
        } else if let Some(at) = star {
            retry += 1;
            vi = retry;
            pi = at + 1;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

// Only lexical operations are allowed here. A scoped row never probes a selection's storage.
pub(crate) fn normalize_local_path(path: &Path) -> Option<PathBuf> {
    let is_nonlocal = |path: &Path| {
        path.as_os_str().as_encoded_bytes().contains(&0)
            || crate::ui_logic_rail_places::under_gvfs(&path.to_string_lossy())
    };
    if !path.is_absolute() || is_nonlocal(path) {
        return None;
    }
    let mut normalized = PathBuf::from("/");
    for component in path.components() {
        match component {
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Normal(name) => normalized.push(name),
            _ => {}
        }
    }
    (!is_nonlocal(&normalized)).then_some(normalized)
}

// The join maps st2 here: `contributing()` keeps enabled plugins with no failure, each `menu-action` kind's `menuActions` block item becomes one contribution with its block glyph and its block `when` (defaulting to the file menu when the block names none), an unreadable block contributes nothing, and a row shows only on the kinds it declares, so an image-only row never lands on notes.txt.
pub fn eligible<'a>(
    contributions: &'a [Contribution],
    background: bool,
    items: &[Item],
    folder: &str,
) -> Vec<&'a Contribution> {
    let scoped_paths = OnceCell::new();
    let want = if background {
        Menu::Background
    } else {
        Menu::File
    };
    contributions
        .iter()
        .filter(|c| {
            c.menus.contains(&want)
                && c.when.min_items <= items.len()
                && match c.when.max_items {
                    Some(max) => items.len() <= max,
                    None => true,
                }
                && items.iter().all(|item| {
                    (c.when.folders || !item.folder)
                        && (c.when.mime.is_empty()
                            || c.when.mime.iter().any(|glob| mime_match(glob, &item.mime)))
                })
                && c.when.under.as_ref().is_none_or(|roots| {
                    !roots.is_empty()
                        && scoped_paths
                            .get_or_init(|| menu_paths(background, items, folder))
                            .as_ref()
                            .is_some_and(|paths| {
                                !paths.is_empty()
                                    && paths
                                        .iter()
                                        .all(|path| roots.iter().any(|root| path.starts_with(root)))
                            })
                })
        })
        .collect()
}

fn menu_paths(background: bool, items: &[Item], folder: &str) -> Option<Vec<PathBuf>> {
    let normalize = |path| normalize_local_path(&crate::bytename::text_path(path));
    if background {
        normalize(folder).map(|path| vec![path])
    } else {
        items.iter().map(|item| normalize(&item.path)).collect()
    }
}

// The dispatch a chosen row fires: the plugin and its action in one leaf.
pub fn leaf(contribution: &Contribution) -> String {
    format!("{}:{}", contribution.plugin, contribution.action)
}
