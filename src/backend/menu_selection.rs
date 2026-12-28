// Menu source identities remain pinned from validation through the operation's worker.
use super::{MenuActions, Selected, Snapshot, MENU_STOPPED, SELECTION_CHANGED};
use crate::backend::{jobwork::SendTransport, trashmanifest::Cancellation, undo::ItemIdentity};
use flea::bytename::ExactText as _;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(super) fn send_validation(op: &str, line: &str) -> Option<(String, SendTransport)> {
    if op != "validate" {
        return None;
    }
    let action = crate::json::field_str(line, "action")?;
    let transport = if action.starts_with("taildrop:")
        || action.starts_with("plugin-send:flea.tailscale:")
    {
        SendTransport::Taildrop
    } else if action.starts_with("airdrop:") || action.starts_with("plugin-send:flea.airdrop:") {
        SendTransport::AirDrop
    } else {
        return None;
    };
    Some((action, transport))
}

impl MenuActions {
    pub(crate) fn selected_path(&self, id: usize, path: &Path) -> Result<Selected, String> {
        let snapshot = self.snapshot.lock().map_err(|_| MENU_STOPPED)?;
        if id == 0 || snapshot.id != id {
            return Err(SELECTION_CHANGED.into());
        }
        snapshot
            .items
            .iter()
            .find(|item| item.path == path)
            .cloned()
            .ok_or_else(|| "That item is no longer selected; reopen the menu.".into())
    }

    pub(crate) fn take_send_selection(
        &self,
        id: usize,
        transport: SendTransport,
    ) -> Result<Vec<Selected>, String> {
        let mut snapshot = self.snapshot.lock().map_err(|_| MENU_STOPPED)?;
        if id == 0 || snapshot.id != id {
            return Err(SELECTION_CHANGED.into());
        }
        match snapshot.validated_send.take() {
            Some((validated, items)) if validated == transport => Ok(items),
            _ => Err(SELECTION_CHANGED.into()),
        }
    }

    pub(crate) fn selection(&self, id: usize) -> Result<Vec<Selected>, String> {
        let snapshot = self.snapshot.lock().map_err(|_| MENU_STOPPED)?;
        if id == 0 || snapshot.id != id || snapshot.items.is_empty() {
            return Err(SELECTION_CHANGED.into());
        }
        Ok(snapshot.items.clone())
    }

    // Issue 397: of several archives the request names one, which must be one the menu captured.
    pub(crate) fn extract_selection(
        &self,
        id: usize,
        archive: &Path,
    ) -> Result<Vec<Selected>, String> {
        let snapshot = self.snapshot.lock().map_err(|_| MENU_STOPPED)?;
        if id == 0 || snapshot.id != id {
            return Err(SELECTION_CHANGED.into());
        }
        if snapshot.items.len() > 1 {
            let item = snapshot.items.iter().find(|item| item.path == archive);
            return item
                .map(|item| vec![item.clone()])
                .ok_or_else(|| SELECTION_CHANGED.into());
        }
        Ok(vec![snapshot.extract_item()?.clone()])
    }
}

impl Snapshot {
    pub(super) fn validate_send(
        &mut self,
        action: &str,
        transport: SendTransport,
        cancel: &Cancellation,
    ) -> Result<String, String> {
        self.validated_send = None;
        let pin = |item: &Selected| {
            cancel.check()?;
            let metadata = item.current()?;
            cancel.note_progress();
            // Even a GVFS item seeded from listing metadata now has an inode to match.
            Ok::<_, String>(Selected::retry_item(
                item.path.clone(),
                ItemIdentity::record(&metadata),
            ))
        };
        let mut items = self.items.iter().map(pin).collect::<Result<Vec<_>, _>>()?;
        if action.starts_with("taildrop:") {
            let cursor = self
                .cursor
                .as_ref()
                .ok_or("The item under the cursor changed; reopen the menu.")?;
            let chosen = match items.into_iter().find(|item| item.path == cursor.path) {
                Some(item) => item,
                None => pin(cursor)?,
            };
            items = vec![chosen];
        }
        let paths: Vec<_> = items
            .iter()
            .map(|item| item.path.exact_text().into_owned())
            .collect();
        self.validated_send = Some((transport, items));
        Ok(format!(
            r#""action":"{}","paths":{},"dest":"""#,
            crate::json::escape(action),
            crate::json::string_array(&paths)
        ))
    }

    pub(super) fn extract_item(&self) -> Result<&Selected, String> {
        let [item] = self.items.as_slice() else {
            return Err(SELECTION_CHANGED.into());
        };
        // Older callers capture one item without a separate cursor identity.
        Ok(self.cursor.as_ref().unwrap_or(item))
    }
}

pub(crate) fn validate_sources(items: Option<&[Selected]>, paths: &[PathBuf]) -> Result<(), String> { validate_with(items, paths, |item| item.current().map(|_| ())) }
pub(crate) fn validate_with(items: Option<&[Selected]>, paths: &[PathBuf], mut check: impl FnMut(&Selected) -> Result<(), String>) -> Result<(), String> {
    let Some(items) = items else { return Ok(()); };
    let captured: HashSet<_> = items.iter().map(|item| item.path.as_path()).collect();
    let requested: HashSet<_> = paths.iter().map(|path| path.as_path()).collect();
    if captured != requested { return Err(SELECTION_CHANGED.into()); }
    for item in items { check(item).map_err(|error| format!("{}: {}", item.path.display(), error))?; }
    Ok(())
}
