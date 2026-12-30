// An older copy step names the items of a folder by its records, and a trip to another drive and back gives them new numbers.
use super::{ItemIdentity, Journal};
use crate::backend::copymanifest::Handle;
use crate::backend::undo::list;
use crate::backend::undorebase::RebaseMap;
use crate::backend::undoshare;

impl Journal {
    // Hands the records of the folders this pass copied back to the steps that made them.
    pub(super) fn refresh_records(&mut self, fresh: Vec<(ItemIdentity, Handle)>) {
        if fresh.is_empty() {
            return;
        }
        // The history names these by a number alone, so they are told by the folder and by what is in it.
        for kept in self.manifests.values_mut() {
            if let Some((_, now)) = fresh.iter().find(|(_, now)| now.root() == kept.root() && kept.same_items(now)) {
                *kept = now.for_root_of(kept);
            }
        }
        match self.shared.clone() {
            Some(shared) => list::unpark(&undoshare::refresh(&shared, fresh)),
            None => {
                let map = RebaseMap::refreshing(fresh.into_iter().map(|(root, now)| (root, now, None)).collect());
                self.entries.iter_mut().flat_map(|entry| &mut entry.steps).for_each(|step| map.refresh(step));
            }
        }
    }
}
