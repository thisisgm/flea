use super::*;

impl Reviewed {
    pub(super) fn with_claimed(
        &self,
        op: Op,
        recovery_root: &Path,
        destination: Option<&Path>,
        before_claim: impl FnOnce(),
        perform: impl FnOnce(&File) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        self.claimed(op, recovery_root, destination, before_claim, |claimed| {
            perform(claimed.quarantine)
        })
    }
    pub fn delete(&self, recovery_root: &Path) -> Result<(), Refusal> {
        self.delete_after(recovery_root, || {})
    }
    pub(super) fn delete_after(&self, recovery_root: &Path, before_claim: impl FnOnce()) -> Result<(), Refusal> {
        self.delete_with(recovery_root, before_claim, |_| {})
    }
    pub(super) fn delete_with(&self, recovery_root: &Path, before_claim: impl FnOnce(), before_remove: impl FnOnce(&Path)) -> Result<(), Refusal> {
        self.tree.as_ref().changed("Trash contents have not been reviewed.").map_err(Refusal::logged)?;
        self.claimed(Op::Delete, recovery_root, None, before_claim, |claimed| {
            before_remove(&fd_path(claimed.quarantine, OsStr::new("payload")));
            self.delete_claimed(claimed, &Cancellation::default(), &mut || {})
        })
    }
}
