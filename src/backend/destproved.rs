// A queued transfer on the server folders its job holds open, so no rename on the server moves a read or a write elsewhere.
use super::{relayed, DestDir};
use crate::backend::collide::Policy;
use crate::backend::menu_actions::Selected;
use crate::backend::opsdispatch::opscope::Proof;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::undo::list::session;
use flea::bytename::ExactText as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::Arc;

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_transfer(
    id: usize, moving: bool, mut paths: Vec<String>, mut dest: PathBuf,
    cancel: Arc<AtomicBool>, tx: Sender<OpMsg>, mut checks: TransferChecks<Policy>, proof: Proof,
) {
    let view = proof.view(&cancel);
    if view.is_empty() {
        return run_transfer_listed(id, moving, paths, dest, cancel, tx, checks, session());
    }
    let held = |path: &Path| Some(view.get(path.parent()?)?.at().join(path.file_name()?));
    for path in &mut paths {
        if let Some(at) = held(&flea::bytename::view(path.as_str())) {
            *path = at.exact_text().into_owned();
        }
    }
    for item in checks.selection.iter_mut().flatten() {
        if let Some(at) = held(&item.path) {
            item.path = at;
        }
    }
    if let Some(folder) = view.get(&dest) {
        match &mut checks.destination {
            // The transfer opens the shown folder itself, so it must be the held one; no folder has this identity.
            Some(shown) if !folder.is(shown) => {
                let gone = shown.gone;
                *shown = Selected::opened(&dest.exact_text(), (0, 0));
                shown.gone = gone;
            }
            Some(_) => {}
            None => dest = folder.at().to_path_buf(),
        }
    }
    let folders: Vec<Arc<DestDir>> = view.into_values().collect();
    let spell = |said| folders.iter().fold(said, |said, folder| folder.answer(said));
    let done = relayed(&tx, spell, |inner| {
        run_transfer_listed(id, moving, paths, dest, cancel, inner, checks, session());
    });
    // The done line lets the drive be ejected, so every folder closes before it goes out.
    drop(folders);
    proof.close();
    if let Some(done) = done {
        let _ = tx.send(done);
    }
}

#[cfg(test)]
#[path = "destproved_tests.rs"]
mod tests;
