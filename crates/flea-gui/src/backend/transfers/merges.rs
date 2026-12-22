//! The folder merges only this backend can undo: the session journal keeps each entry, but the manifest naming what it made lives in this process.
use super::{Backend, Kind, Transfers};
use flea::json::{field_str, field_usize};

impl Transfers {
    /// Sample input: {"t":"transferdone","id":12,"ok":1,"failed":0,"skipped":0,"cancelled":false,"merged":212,"keptBoth":3,"into":"trip"} or {"t":"undone","op":"merge","ok":true}.
    /// Read before the done line drops the record that says whether `id` moved.
    pub(super) fn merged(&mut self, line: &str, id: Option<usize>) {
        let merge = || field_str(line, "op").as_deref() == Some("merge");
        match field_str(line, "t").as_deref() {
            Some("transferdone") if landed(line) && !self.moved(id) => self.merges += 1,
            Some("undone") if merge() => self.merges = self.merges.saturating_sub(1),
            Some("redone") if merge() => self.merges += 1,
            _ => {}
        }
    }

    /// A merge that moves journals each file on its own, so any backend undoes it.
    fn moved(&self, id: Option<usize>) -> bool {
        let sent = self.sent.iter().find(|sent| sent.id == id);
        let held = || self.held.iter().find(|held| Some(held.id) == id);
        let kind = sent
            .map(|sent| sent.kind)
            .or_else(|| held().map(|held| held.kind));
        id.is_some() && kind == Some(Kind::Move)
    }
}

/// Only a merge's done line carries `merged`; zero means nothing landed, so no manifest was recorded.
fn landed(line: &str) -> bool {
    field_usize(line, "merged").is_some_and(|merged| merged > 0)
}

impl Backend {
    /// Whether a merge made here can still be undone, which no other backend can do for it.
    pub(crate) fn holds_merge_undo(&self) -> bool {
        self.lock().merges > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DONE: &str = r#"{"t":"transferdone","id":12,"ok":1,"failed":0,"skipped":0,"cancelled":false,"retryPaths":[],"durable":false,"note":"","merged":212,"keptBoth":3,"into":"trip"}"#;

    fn run(op: &str, done: &str) -> Transfers {
        let mut kept = Transfers::default();
        kept.sent(
            &format!(r#"{{"c":"transfer","op":"{op}","paths":["/a/trip"],"dest":"/b","collide":"merge","collideId":1,"inner":"keep"}}"#),
            None,
        );
        let moving = op == "move";
        kept.answered(&format!(
            r#"{{"t":"transferstarted","id":12,"n":1,"moving":{moving}}}"#
        ));
        kept.answered(done);
        assert!(!kept.working(), "the transfer itself has ended");
        kept
    }

    #[test]
    fn a_merge_is_held_until_its_undo_and_again_after_a_redo() {
        let mut kept = run("copy", DONE);
        assert_eq!(kept.merges, 1);
        kept.answered(r#"{"t":"undone","op":"mkdir","ok":true}"#);
        kept.answered(
            r#"{"t":"error","where":"undo","path":"","msg":"the undo history is busy; try again"}"#,
        );
        assert_eq!(
            kept.merges, 1,
            "another undo or a refused one spends nothing"
        );
        kept.answered(r#"{"t":"undone","op":"merge","ok":true}"#);
        assert_eq!(kept.merges, 0);
        kept.answered(r#"{"t":"redone","op":"merge","ok":true}"#);
        assert_eq!(kept.merges, 1);
        kept.stop();
        assert_eq!(kept.merges, 0, "the manifests died with the process");
    }

    #[test]
    fn only_a_copying_merge_that_may_have_landed_is_held() {
        assert_eq!(run("move", DONE).merges, 0, "a move journals each file");
        let plain =
            r#"{"t":"transferdone","id":12,"ok":1,"failed":0,"skipped":0,"cancelled":false}"#;
        assert_eq!(run("copy", plain).merges, 0, "a plain copy is no merge");
        let none = DONE.replace("212", "0");
        assert_eq!(run("copy", &none).merges, 0, "every file was skipped");
        let cancelled = none.replace(r#""cancelled":false"#, r#""cancelled":true"#);
        let failed = none.replace(r#""failed":0"#, r#""failed":1"#);
        for empty in [cancelled, failed] {
            assert_eq!(run("copy", &empty).merges, 0, "{empty}");
        }
        let partial_fail = DONE.replace(r#""failed":0"#, r#""failed":1"#);
        let partial_cancel = DONE.replace(r#""cancelled":false"#, r#""cancelled":true"#);
        for part in [partial_fail, partial_cancel] {
            assert_eq!(run("copy", &part).merges, 1, "{part}");
        }
    }
}
