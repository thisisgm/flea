//! Captured paths and file kinds cover selected rows outside the held viewport.
use crate::{navigation::history, state::Shell};
use flea::{jsondoc::Json, ui_logic_context_menus::build, ui_logic_custom_actions::plugins::Item};

pub(super) struct Selection {
    side: usize,
    id: u64,
    names: Vec<String>,
    modes: Vec<u32>,
    paths: Option<Vec<String>>,
}

impl Shell {
    /// True when a current capture's selected names were stored, so the open card must rebuild its rows.
    // Sample input: {"t":"menuaction","op":"snapshot","id":7,"ok":true,"names":["notes.txt","Photos"],"kinds":[33188,16877],"paths":["/home/gm/notes.txt","/home/gm/Photos"]}
    pub(crate) fn plugin_selection_reply(&mut self, side: usize, reply: &Json) -> bool {
        if reply.get("t").and_then(Json::as_str) != Some("menuaction")
            || reply.get("op").and_then(Json::as_str) != Some("snapshot")
            || reply.get("ok").and_then(Json::as_bool) != Some(true)
        {
            return false;
        }
        let Some(id) = reply.get("id").and_then(|v| match v {
            Json::Num(n) => n.parse::<u64>().ok(),
            _ => None,
        }) else {
            return false;
        };
        let Some(capture) = self.menu.captured.as_ref().filter(|c| {
            c.id == id
                && c.side == side
                && !c.background
                && c.rows.len() <= crate::g2::plugins::limits::SELECTION
        }) else {
            return false;
        };
        let Some(names) = reply
            .get("names")
            .and_then(Json::as_array)
            .filter(|names| names.len() == capture.rows.len())
        else {
            return false;
        };
        let Some(modes) = reply
            .get("kinds")
            .and_then(Json::as_array)
            .filter(|modes| modes.len() == names.len())
        else {
            return false;
        };
        let paths = reply
            .get("paths")
            .and_then(Json::as_array)
            .filter(|paths| paths.len() == names.len())
            .and_then(|paths| {
                paths
                    .iter()
                    .map(|path| {
                        path.as_str()
                            .filter(|path| !path.is_empty())
                            .map(str::to_owned)
                    })
                    .collect::<Option<Vec<_>>>()
            });
        let Some(names) = names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let name = name.as_str()?;
                if name.is_empty() {
                    let path = &paths.as_ref()?[index];
                    let path = flea::bytename::text_path(path);
                    let name = path.file_name()?;
                    return Some(name.to_string_lossy().into_owned());
                }
                (name.len() <= super::super::limits::TEXT
                    && !name.contains(['/', '\0'])
                    && !matches!(name, "." | ".."))
                .then(|| name.to_owned())
            })
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        let Some(modes) = modes
            .iter()
            .map(|mode| match mode {
                Json::Num(n) => n.parse::<u32>().ok(),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        self.menu.plugin_runtime.selection = Some(Selection {
            side,
            id,
            names,
            modes,
            paths,
        });
        true
    }

    pub(super) fn plugin_menu_items(&self, side: usize, background: bool) -> Option<Vec<Item>> {
        if background {
            return Some(Vec::new());
        }
        let capture = self
            .menu
            .captured
            .as_ref()
            .filter(|capture| capture.side == side && !capture.background)?;
        let host = self.panes.get(side)?.as_ref()?;
        if capture.identity != self.menu_identity()
            || capture.rows.len() > super::super::limits::SELECTION
        {
            return None;
        }
        let base = if capture.external(host) {
            &capture.path
        } else {
            host.search.owner.session.base_of(&capture.path)
        };
        let held_path = |index| {
            capture
                .row(host, index)
                .map(|row| history::join(base, &row.name))
                .unwrap_or_default()
        };
        if let Some(selection) = self
            .menu
            .plugin_runtime
            .selection
            .as_ref()
            .filter(|selection| selection.side == side && selection.id == capture.id)
        {
            return Some(
                selection
                    .names
                    .iter()
                    .zip(&selection.modes)
                    .zip(&capture.rows)
                    .enumerate()
                    .map(|(at, ((name, mode), &index))| {
                        let path = selection
                            .paths
                            .as_ref()
                            .map_or_else(|| held_path(index), |paths| paths[at].clone());
                        self.plugin_menu_item(path, name, mode & build::S_IFMT == build::S_IFDIR)
                    })
                    .collect(),
            );
        }
        capture
            .rows
            .iter()
            .map(|&index| {
                let row = capture.row(host, index)?;
                Some(self.plugin_menu_item(history::join(base, &row.name), &row.name, row.dir))
            })
            .collect()
    }

    fn plugin_menu_item(&self, path: String, name: &str, folder: bool) -> Item {
        let mime = if folder {
            "inode/directory"
        } else {
            self.menu
                .plugin_runtime
                .mimes
                .as_ref()
                .and_then(|db| db.lookup(name))
                .unwrap_or("application/octet-stream")
        };
        Item {
            path,
            mime: mime.into(),
            folder,
        }
    }
}
