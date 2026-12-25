// Render the jobs wire and headings from the loop-owned job state.
use super::jobs::{Job, State};
use crate::json::escape;

// A job or a shelf drop names every path it reads or writes once, and its kind, so an eject can wait for it and say what it waits for.
pub(crate) fn roots_line(
    id: usize,
    job: bool,
    kind: &str,
    request: Option<usize>,
    paths: &[String],
) -> String {
    let paths: Vec<_> = paths
        .iter()
        .map(|path| format!("\"{}\"", escape(path)))
        .collect();
    let request = request
        .map(|request| format!(r#","requestId":{request}"#))
        .unwrap_or_default();
    format!(
        r#"{{"t":"roots","id":{id},"job":{job},"kind":"{}"{request},"paths":[{}]}}"#,
        escape(kind),
        paths.join(",")
    )
}

impl super::jobwork::Work {
    pub(crate) fn provider(&self) -> &'static str {
        use super::jobwork::SendTransport;
        match self {
            Self::Send { transport: SendTransport::LocalSend, .. } => "localsend",
            Self::Send { transport: SendTransport::Taildrop, .. } => "taildrop",
            Self::Send { transport: SendTransport::AirDrop, .. } => "airdrop",
            Self::Rclone(_) => "rclone",
            _ => "",
        }
    }

    // The id of the send request that started this work, which its client holds the paths under until the roots line lands.
    pub(crate) fn request(&self) -> Option<usize> {
        match self {
            Self::Send { request, .. } => Some(*request),
            Self::Rclone(send) => Some(send.request),
            _ => None,
        }
    }

    // Every path the work reads or writes, which a client checks before it releases a volume.
    pub(crate) fn roots(&self) -> Vec<String> {
        let (paths, selection, written) = match self {
            Self::Rclone(send) => (&send.paths, &send.selection, Vec::new()),
            Self::Transfer {
                paths,
                dest,
                selection,
                destination,
                ..
            } => {
                let mut written = vec![dest.clone()];
                written.extend(destination.as_ref().map(|held| held.path.clone()));
                (paths, selection, written)
            }
            Self::Archive {
                paths,
                archive,
                dest,
                selection,
                ..
            } => (paths, selection, vec![archive.clone(), dest.clone()]),
            Self::Action {
                paths, selection, ..
            }
            | Self::Send {
                paths, selection, ..
            } => (paths, selection, Vec::new()),
        };
        let mut roots = paths.clone();
        let named = selection
            .iter()
            .flatten()
            .map(|item| &item.path)
            .chain(&written);
        roots.extend(named.map(|path| path.to_string_lossy().into_owned()));
        roots.retain(|path| !path.is_empty());
        roots.sort();
        roots.dedup();
        roots
    }
}

impl Job {
    pub(super) fn wait_name(&self) -> &str {
        match self.kind.as_str() {
            "copy" => "copy",
            "move" => "move",
            "compress" => "compression",
            "extract" => "extraction",
            _ => "job",
        }
    }

    pub fn head(&self) -> String {
        if self.state == State::Failed {
            return match self.kind.as_str() {
                "copy" => "Copy failed".into(),
                "move" => "Move failed".into(),
                "send" => "Send failed".into(),
                "compress" => "Compression failed".into(),
                "extract" => "Extraction failed".into(),
                "emptyTrash" => "Emptying Trash failed".into(),
                _ => format!("{} failed", self.label),
            };
        }
        if self.phase == "checking" {
            return format!("Checking {} items on {}", self.total, self.target);
        }
        if !self.receipt.is_empty() {
            return self.receipt.clone();
        }
        if self.kind == "extract" && self.total == 0 {
            return if self.done == 0 {
                "Extracting".into()
            } else {
                format!("Extracting {} items", self.done)
            };
        }
        if self.kind == "emptyTrash" {
            return "Emptying Trash".into();
        }
        if self.state == State::Waiting {
            return match self.kind.as_str() {
                "copy" => format!("Copy {} items to {}", self.total, self.target),
                "move" => format!("Move {} items to {}", self.total, self.target),
                "compress" => format!("Compress {} items to {}", self.total, self.target),
                _ => self.label.clone(),
            };
        }
        let at = self.at();
        match self.kind.as_str() {
            "copy" => format!("Copying {} of {} to {}", at, self.total, self.target),
            "move" => format!("Moving {} of {} to {}", at, self.total, self.target),
            "extract" => format!("Extracting {} of {}", at, self.total),
            "compress" => format!("Compressing {} items", self.total),
            "send" => format!("Sending {} of {} to {}", at, self.total, self.target),
            _ => format!("{} · {} of {}", self.label, at, self.total),
        }
    }

    // The item a running head counts to, one-based; a done job counts what it finished.
    fn at(&self) -> usize {
        if self.state == State::Done {
            self.done
        } else {
            self.index
                .map(|i| i + 1)
                .unwrap_or(self.done)
                .min(self.total)
        }
    }

    // The head stays for readers without a catalog; target, at and label let a front end build it in its own language.
    pub fn json(&self) -> String {
        let state = match self.state {
            State::Waiting => "waiting",
            State::Running => "running",
            State::Failed => "failed",
            State::Done => "done",
        };
        let output: Vec<_> = self
            .output
            .iter()
            .map(|line| format!("\"{}\"", escape(line)))
            .collect();
        let bytes = !matches!(self.kind.as_str(), "action" | "emptyTrash");
        format!(
            r#"{{"id":{},"kind":"{}","head":"{}","file":"{}","done":{},"total":{},"bytes":{},"totalBytes":{},"itemBytes":{},"rate":{},"left":{},"state":"{}","reason":"{}","output":[{}],"undo":{},"cancelled":{},"phase":"{}","check":"{}","receipt":"{}","note":"{}","target":"{}","at":{},"label":"{}","provider":"{}"}}"#,
            self.id,
            escape(&self.kind),
            escape(&self.head()),
            escape(&self.file),
            self.done,
            self.total,
            if bytes {
                self.bytes.to_string()
            } else {
                "null".into()
            },
            if bytes {
                self.total_bytes.to_string()
            } else {
                "null".into()
            },
            self.item_bytes,
            self.rate,
            self.left
                .map(|v| v.to_string())
                .unwrap_or_else(|| "null".into()),
            state,
            escape(&self.reason),
            output.join(","),
            self.undo,
            self.cancelled,
            escape(&self.phase),
            escape(&self.check),
            escape(&self.receipt),
            if self.cancelled && !self.receipt.is_empty() {
                "not checked"
            } else {
                ""
            },
            escape(&self.target),
            self.at(),
            escape(&self.label),
            escape(self.provider)
        )
    }
}

#[cfg(test)]
#[path = "jobview_tests.rs"]
mod tests;
