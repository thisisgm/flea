//! Files held over or released on a Tailnet machine that takes Taildrop.
use super::*;
use flea::ui_logic_rail_places::rail::RailEntry;

impl Shell {
    /// Only an online machine that accepts files takes this lift, and never one that carries a folder the pane can see.
    pub(super) fn taildrop_place(&self, entry: &RailEntry, lift: &Lift) -> Option<Place> {
        let peer = self.plugins.tailnet.get(&entry.id)?;
        if !peer.online || peer.taildrop.is_empty() {
            return None;
        }
        let held = &self.panes.get(lift.side)?.as_ref()?.pane.held;
        let folder = held.listing == lift.listing
            && lift
                .rows
                .iter()
                .any(|row| held.row(*row).is_some_and(folder_row));
        (!folder).then(|| Place::Taildrop(entry.id.clone()))
    }

    /// The machine is read again at the release, since it may have left while the drag was held.
    pub(crate) fn taildrop_lift(
        &mut self,
        side: usize,
        id: &str,
        lift: Lift,
        cx: &mut Context<Self>,
    ) {
        let peer = self.plugins.tailnet.get(id).cloned();
        let peer = peer.filter(|peer| peer.online && !peer.taildrop.is_empty());
        let Some(peer) = peer else {
            let gone = self.locale.catalog.tr("send.providers.taildrop_gone");
            return self.opener_say(side, gone, true, cx);
        };
        if let Some(paths) = lift.paths {
            self.taildrop_files(side, &peer, paths, cx);
        }
    }
}
