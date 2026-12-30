// New records for the older steps whose folder Undo copied back from another drive.
use super::{diagnostic, load, lock, store, trimmed_to_fit, Shared};
use crate::backend::copymanifest::Handle;
use crate::backend::undo::ItemIdentity;
use crate::backend::undorebase::RebaseMap;

// Files the records beside the history and hands them to the steps they belong to. The answer is the numbers they are filed by,
// which stay locked until the caller lets them go. A step that gets none keeps its old records, and those refuse.
pub(crate) fn refresh(shared: &Shared, fresh: Vec<(ItemIdentity, Handle)>) -> Vec<u64> {
    // Written before the history is locked, since a sweep takes the two locks the other way round.
    let filed: Vec<_> = fresh
        .into_iter()
        .filter_map(|(root, records)| records.saved_in(&shared.dir).map(|(saved, nonce)| (root, saved, Some(nonce))))
        .collect();
    let nonces = filed.iter().filter_map(|(.., nonce)| *nonce).collect();
    if !filed.is_empty() {
        let _ = hand_over(shared, &RebaseMap::refreshing(filed));
    }
    nonces
}

fn hand_over(shared: &Shared, map: &RebaseMap) -> Result<(), ()> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(shared, map)?;
    if !trimmed_to_fit(&mut staged) {
        return Ok(());
    }
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))
}
