// Keep bounded errors and absolute byte samples from rclone.
use crate::jsondoc::{parse, Json};
use std::collections::{HashMap, HashSet};

// Bytes kept from one log row's error, skip or file name, so a long row cannot grow the job line.
const MAX_TEXT: usize = 4096;

#[derive(Default)]
pub(super) struct Log {
    pub bytes: u64,
    pub total: u64,
    pub size: u64,
    pub file: String,
    pub rate: u64,
    pub left: Option<u64>,
    pub transfers: usize,
    pub fatal_error: bool,
    pub matched_files: Option<usize>,
    pub error: String,
    pub no_hash: bool,
    pub skipped: String,
    file_error: bool,
    // Only a batch asks which file failed, so a folder of a million files keeps no names.
    pub files: Option<Files>,
}

// What rclone said about each file of a batch, by its name in the list.
#[derive(Default)]
pub(super) struct Files {
    pub copied: HashSet<String>,
    pub errors: HashMap<String, String>,
    pub skipped: HashMap<String, String>,
}

fn number(value: Option<&Json>) -> u64 {
    value
        .and_then(Json::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
        .max(0.0) as u64
}

// Before JSON logging starts, rclone 1.60 can print this diagnostic with or without a timestamp.
// Rebuild it from the type alone. Arbitrary stderr can include paths and credentials.
fn unknown_backend(text: &str) -> Option<&str> {
    let message = if text.starts_with("Failed") {
        text
    } else {
        let (stamp, message) = text.split_at_checked(20)?;
        for (byte, pattern) in stamp.bytes().zip(b"0000/00/00 00:00:00 ") {
            if !(byte == *pattern || (*pattern == b'0' && byte.is_ascii_digit())) {
                return None;
            }
        }
        message
    };
    let name = message.strip_prefix("Failed to backend: didn't find backend called \"")?.strip_suffix('"')?;
    (!name.is_empty() && name.len() <= 48 && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
        .then_some(name)
}

impl Log {
    pub fn per_file() -> Self {
        Self { files: Some(Files::default()), ..Self::default() }
    }

    // Sample input: {"level":"error","object":"a.jpg","msg":"md5 differ"} or {"level":"notice","msg":"...","stats":{"bytes":4000,"totalBytes":12000,"speed":240000.0,"eta":3,"transferring":[{"name":"a.jpg","size":12000}]}}.
    pub fn line(&mut self, text: &str) -> bool {
        let Ok(row) = parse(text) else {
            if let (true, Some(name)) = (self.error.is_empty(), unknown_backend(text)) {
                self.error = format!("Unknown rclone backend \"{name}\".");
            }
            return false;
        };
        let level = row.get("level").and_then(Json::as_str);
        let msg = row.get("msg").and_then(Json::as_str).unwrap_or_default();
        let object = row.get("object").and_then(Json::as_str).unwrap_or_default();
        if msg.contains("hashes could not be checked") || msg.contains("could not check hash") {
            self.no_hash = true;
        }
        if let Some(count) = msg
            .strip_suffix(" matching files")
            .and_then(|prefix| prefix.parse::<usize>().ok())
        {
            self.matched_files = Some(count);
        }
        if msg.starts_with("Can't follow symlink without -L/--copy-links")
            || msg.starts_with("Can't transfer non file/directory")
        {
            let detail = bounded(&format!("{}: {}", object, msg));
            if self.skipped.is_empty() {
                self.skipped = detail.clone();
            }
            if let Some(files) = self.files.as_mut().filter(|_| !object.is_empty()) {
                files.skipped.entry(bounded(object)).or_insert(detail);
            }
        }
        if msg.starts_with("Duplicate ")
            && msg.contains("found in source")
            && let Some(files) = self.files.as_mut().filter(|_| !object.is_empty())
        {
            let detail = bounded(&format!("{}: {}", object, msg));
            files.skipped.entry(bounded(object)).or_insert(detail);
        }
        let copied = level == Some("info")
            && !object.is_empty()
            && (msg.starts_with("Copied ") || msg.starts_with("Multi-thread Copied "));
        if let Some(files) = self.files.as_mut().filter(|_| copied) {
            let name = bounded(object);
            // A later retry attempt can copy a file that logged an error on an earlier attempt.
            files.errors.remove(&name);
            if files.errors.is_empty() {
                self.file_error = false;
            }
            files.copied.insert(name);
        }
        // rclone 1.75 ends a failed command with a notice row "Failed to <command>: <cause>", its whole cause.
        let summary = object.is_empty() && msg.starts_with("Failed to ");
        let is_error = matches!(level, Some("error" | "critical" | "alert" | "emergency"));
        if let Some(files) = self.files.as_mut().filter(|_| is_error && !object.is_empty()) {
            files.errors.entry(bounded(object)).or_insert_with(|| bounded(msg));
        }
        if (summary || is_error)
            && !self.file_error
            && (self.error.is_empty() || !object.is_empty() || summary)
        {
            self.error = bounded(&format!(
                "{}{}{}",
                object,
                if object.is_empty() { "" } else { ": " },
                msg
            ));
            self.file_error = !object.is_empty();
        }
        let Some(stats) = row.get("stats") else {
            return false;
        };
        self.bytes = self.bytes.max(number(stats.get("bytes")));
        self.total = self
            .total
            .max(number(stats.get("totalBytes")))
            .max(self.bytes);
        self.rate = number(stats.get("speed"));
        self.transfers = self.transfers.max(number(stats.get("transfers")) as usize);
        self.fatal_error |= stats
            .get("fatalError")
            .and_then(Json::as_bool)
            .unwrap_or(false);
        self.left = stats
            .get("eta")
            .and_then(Json::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v.ceil() as u64);
        if let Some(current) = stats
            .get("transferring")
            .and_then(Json::as_array)
            .and_then(|items| items.first())
        {
            self.file = bounded(
                current
                    .get("name")
                    .and_then(Json::as_str)
                    .unwrap_or_default(),
            );
            self.size = number(current.get("size"));
        }
        true
    }

    pub fn done_in_batch(&self, count: usize) -> usize {
        let copied = self.files.as_ref().map_or(0, |files| files.copied.len());
        self.transfers.max(copied).min(count)
    }

    // A failure sentence followed by the error rclone itself logged, already bounded, when there is one.
    pub fn explain(&self, sentence: String) -> String {
        if self.error.is_empty() {
            sentence
        } else {
            format!("{} {}", sentence, self.error)
        }
    }
}

fn bounded(text: &str) -> String {
    let mut end = text.len().min(MAX_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rclone_checksum_failure_keeps_the_file_diagnostic_after_the_summary() {
        let mut log = Log::default();
        log.line(r#"{"level":"error","msg":"checking failed"}"#);
        log.line(r#"{"level":"error","object":"two words.jpg","msg":"md5 differ"}"#);
        log.line(r#"{"level":"error","msg":"Failed to check: 1 differences found"}"#);
        assert_eq!(log.error, "two words.jpg: md5 differ");
    }

    #[test]
    fn rclone_command_failure_notice_is_the_cause_unless_a_file_failed() {
        let mut log = Log::default();
        log.line(r#"{"level":"notice","msg":"Failed to backend: didn't find backend called \"nosuchbackend\"","source":"cmd/cmd.go:334"}"#);
        assert_eq!(
            log.error,
            "Failed to backend: didn't find backend called \"nosuchbackend\""
        );
        let mut log = Log::default();
        log.line(r#"{"level":"error","msg":"Attempt 1/3 failed with 1 errors and: mkdir /r/afile: not a directory"}"#);
        log.line(r#"{"level":"notice","msg":"Failed to mkdir: mkdir /r/afile: not a directory"}"#);
        assert_eq!(
            log.error,
            "Failed to mkdir: mkdir /r/afile: not a directory"
        );
        let mut log = Log::default();
        log.line(r#"{"level":"error","object":"a.jpg","msg":"Failed to copy: connection reset"}"#);
        log.line(r#"{"level":"notice","msg":"Failed to copyto: connection reset"}"#);
        assert_eq!(log.error, "a.jpg: Failed to copy: connection reset");
        let mut log = Log::default();
        log.line(r#"{"level":"notice","object":"a.jpg","msg":"Failed to set modification time"}"#);
        assert!(log.error.is_empty());
    }

    #[test]
    fn rclone_json_stats_are_monotonic_and_retain_speed_eta_and_file() {
        let mut log = Log::default();
        assert!(log.line(r#"{"stats":{"bytes":795100,"totalBytes":1700000,"speed":240000.0,"eta":3,"transferring":[{"name":"DSC_4821.jpg","size":565800}]}}"#));
        assert_eq!(
            (log.bytes, log.total, log.rate, log.left),
            (795100, 1700000, 240000, Some(3))
        );
        assert_eq!((log.file.as_str(), log.size), ("DSC_4821.jpg", 565800));
        log.line(r#"{"stats":{"bytes":1,"eta":null}}"#);
        assert_eq!(log.bytes, 795100);
        assert_eq!(log.left, None);
        assert!(!log.line("not JSON"));
        log.line(r#"{"level":"error","object":"bad.jpg","msg":"md5 differ"}"#);
        assert_eq!(log.error, "bad.jpg: md5 differ");
        log.line(r#"{"msg":"1 hashes could not be checked"}"#);
        assert!(log.no_hash);
    }

    #[test]
    fn rclone_batch_log_tracks_per_object_errors_copies_retries_and_matches() {
        let mut log = Log::per_file();
        log.line(r#"{"level":"error","object":"a.txt","msg":"Failed to copy: transient"}"#);
        log.line(r#"{"level":"info","object":"a.txt","msg":"Copied (new)"}"#);
        log.line(r#"{"level":"error","object":"b.txt","msg":"Failed to copy: permission denied"}"#);
        log.line(r#"{"level":"notice","msg":"2 matching files"}"#);
        log.line(r#"{"stats":{"bytes":100,"totalBytes":200,"transfers":2,"fatalError":true}}"#);
        let files = log.files.as_ref().unwrap();
        assert!(!files.errors.contains_key("a.txt"));
        assert!(files.copied.contains("a.txt"));
        assert_eq!(
            files.errors.get("b.txt").map(String::as_str),
            Some("Failed to copy: permission denied")
        );
        assert_eq!(log.done_in_batch(5), 2);
        assert_eq!(log.matched_files, Some(2));
        assert!(log.fatal_error);

        let mut folder = Log::default();
        folder.line(r#"{"level":"info","object":"a.txt","msg":"Copied (new)"}"#);
        folder.line(r#"{"level":"error","object":"b.txt","msg":"Failed to copy"}"#);
        assert!(folder.files.is_none());
        assert!(folder.error.starts_with("b.txt"), "{}", folder.error);
    }
}

#[test]
fn older_rclone_reports_only_the_backend_name() {
    for stamp in ["", "2026/12/30 10:08:06 "] {
        let mut log = Log::default();
        let prefix = format!("{stamp}Failed to backend: didn't find backend called");
        for sensitive in ["token=private", "user:pass@host", "/secret/dir", "name\nprivate", &"x".repeat(128)] {
            log.line(&format!("{prefix} \"{sensitive}\""));
            assert!(log.error.is_empty());
        }
        log.line(&format!("{prefix} \"nosuchbackend\""));
        assert_eq!(log.error, "Unknown rclone backend \"nosuchbackend\".");
    }
}
