//! The writes a backend was sent and has not answered, so its pane is never let go in the middle of one.
use flea::json::field_str;

/// Each write command and the reply type that ends it; a refusal names the command in its `where` instead.
const WRITES: [(&str, &str); 14] = [
    ("trash", "trashed"),
    ("duplicate", "duplicated"),
    ("mkdir", "made"),
    ("pasteimage", "made"),
    ("newfile", "newFile"),
    ("rename", "renamed"),
    ("bulkrename", "bulkrenamed"),
    ("link", "linked"),
    ("settags", "settagged"),
    ("permissionsBatch", "applyMany"),
    ("undo", "undone"),
    ("redo", "redone"),
    ("flash", "flashdone"),
    ("flasheject", "flasheject"),
];

#[derive(Default)]
pub(crate) struct Writes(Vec<&'static str>);

impl Writes {
    /// Sample input: {"c":"trash","paths":["/a/f"]} or {"c":"menuaction","op":"settags","id":7,"change":"add","tag":"Red"}.
    pub(super) fn sent(&mut self, line: &str) -> Option<&'static str> {
        let mut command = field_str(line, "c")?;
        if command == "menuaction" {
            command = field_str(line, "op").filter(|op| op == "settags")?;
        }
        let (write, _) = WRITES.iter().find(|(write, _)| *write == command)?;
        self.0.push(write);
        Some(write)
    }

    /// The newest `command` never reached the backend, so no answer will end it.
    pub(super) fn withdraw(&mut self, command: &str) {
        if let Some(at) = self.0.iter().rposition(|write| *write == command) {
            self.0.remove(at);
        }
    }

    /// Sample input: {"t":"made","ok":true,"path":"/a/New"}, {"t":"menuaction","id":3,"op":"newFile","ok":true} or {"t":"error","where":"trash","path":"","msg":"..."}.
    pub(super) fn answered(&mut self, line: &str) {
        if self.0.is_empty() {
            return;
        }
        let kind = field_str(line, "t").unwrap_or_default();
        let at = match kind.as_str() {
            "error" => self.refused(line),
            // These two replies are shared by reads, so their op names the write.
            "menuaction" | "permissions" => self.ended(&field_str(line, "op").unwrap_or_default()),
            _ => self.ended(&kind),
        };
        if let Some(at) = at {
            self.0.remove(at);
        }
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn any(&self) -> bool {
        !self.0.is_empty()
    }

    fn ended(&self, reply: &str) -> Option<usize> {
        let mut sent = self.0.iter();
        sent.position(|write| WRITES.contains(&(*write, reply)))
    }

    // An undo fails under its failing step's own name, and the child answers it before it reads another line.
    fn refused(&self, line: &str) -> Option<usize> {
        let mut place = field_str(line, "where").unwrap_or_default();
        if place == "stale" {
            place = field_str(line, "path").unwrap_or_default();
        }
        let named = |name: &str| self.0.iter().position(|write| *write == name);
        let write = match place.as_str() {
            "tags" => "settags",
            // The rename ended with a copy left behind, which its reply names instead of the command.
            "rename-kept" | "rename-stranded" => "rename",
            place => place,
        };
        named(write)
            .or_else(|| (place == "journal").then_some(0))
            .or_else(|| named("undo"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_write_holds_until_its_own_answer() {
        for (command, reply) in WRITES {
            let line = match reply {
                "newFile" | "applyMany" => {
                    format!(r#"{{"t":"menuaction","id":1,"op":"{reply}","ok":true}}"#)
                }
                _ => format!(r#"{{"t":"{reply}","ok":true}}"#),
            };
            let refusal = format!(r#"{{"t":"error","where":"{command}","path":"","msg":"no"}}"#);
            for answer in [line, refusal] {
                let mut writes = Writes::default();
                assert!(writes.sent(&format!(r#"{{"c":"{command}"}}"#)).is_some());
                writes.answered(r#"{"t":"rows","start":0}"#);
                writes.answered(r#"{"t":"slow","op":"rename"}"#);
                assert!(writes.any(), "{command} is still out");
                writes.answered(&answer);
                assert!(!writes.any(), "{command} ended on {answer}");
            }
        }
    }

    #[test]
    fn reads_are_not_writes_and_a_line_never_sent_is_withdrawn() {
        let mut writes = Writes::default();
        for read in [
            r#"{"c":"list","path":"/a"}"#,
            r#"{"c":"menuaction","op":"snapshot","id":4}"#,
        ] {
            assert!(writes.sent(read).is_none());
        }
        let command = writes
            .sent(r#"{"c":"menuaction","op":"settags","id":4,"change":"add","tag":"Red"}"#)
            .unwrap();
        assert_eq!(command, "settags");
        writes.withdraw(command);
        assert!(!writes.any());
    }

    #[test]
    fn a_rename_that_left_a_copy_behind_has_ended() {
        for answer in [
            r#"{"t":"error","where":"rename-kept","path":"/a/f","msg":"Permission denied (os error 13)"}"#,
            r#"{"t":"error","where":"rename-stranded","path":"/a/f","msg":"the file was left as .flea-part in this folder: no"}"#,
        ] {
            let mut writes = Writes::default();
            writes.sent(r#"{"c":"trash","paths":["/a/h"]}"#);
            writes.sent(r#"{"c":"rename","path":"/a/f","to":"g"}"#);
            writes.answered(answer);
            assert_eq!(writes.0, ["trash"], "only the rename ended on {answer}");
            // An undo that puts a rename back can end the same way, with no rename out.
            writes.sent(r#"{"c":"undo"}"#);
            writes.answered(answer);
            assert_eq!(writes.0, ["trash"], "only the undo ended on {answer}");
        }
    }

    #[test]
    fn a_failed_undo_ends_under_the_name_of_its_failing_step() {
        let mut writes = Writes::default();
        writes.sent(r#"{"c":"trash","paths":["/a/f"]}"#);
        writes.sent(r#"{"c":"undo"}"#);
        writes.answered(r#"{"t":"error","where":"copy","path":"/a","msg":"no"}"#);
        assert_eq!(writes.0, ["trash"], "only the undo ended");
        writes.answered(r#"{"t":"trashed","id":1,"ok":1,"failed":0,"moved":[]}"#);
        assert!(!writes.any());
    }
}
