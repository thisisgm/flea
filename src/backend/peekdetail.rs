//! Optional viewport metadata for TUI previews and GPUI custom folder icons; name-only peeks skip it.
use flea::custom_icons::LocalMounts;

#[derive(Default)]
pub(super) struct Fields {
    details: bool,
    mounts: Option<LocalMounts>,
}

impl Fields {
    pub(super) fn new(details: bool, folder_mtimes: bool) -> Self {
        Self {
            details,
            mounts: folder_mtimes.then(LocalMounts::cached).flatten(),
        }
    }

    pub(super) fn row(&self, base: &str, name: &str, folder: bool) -> String {
        let Some(mounts) = self.mounts.as_ref().filter(|_| folder) else {
            return fields(base, name, self.details);
        };
        let path = flea::bytename::view(base).join(flea::bytename::view(name));
        if mounts.for_path(&path).is_none() {
            return fields(base, name, self.details);
        }
        let metadata = super::statx::entry(&path);
        let mut out = fields_with(self.details, || metadata.map(|meta| (meta.size, meta.mode)));
        if let Some(meta) = metadata {
            use std::fmt::Write as _;
            let _ = write!(out, r#","m":{}"#, meta.mtime.0);
        }
        out
    }
}

pub fn fields(base: &str, name: &str, enabled: bool) -> String {
    fields_with(enabled, || {
        super::statx::entry(&flea::bytename::view(base).join(flea::bytename::view(name)))
            .map(|meta| (meta.size, meta.mode))
    })
}
fn fields_with(enabled: bool, stat: impl FnOnce() -> Option<(u64, u32)>) -> String {
    if !enabled {
        return String::new();
    }
    let (size, mode) = stat().unwrap_or((0, 0));
    format!(r#","s":{size},"p":{mode}"#)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordinary_peeks_never_call_the_metadata_reader() {
        assert_eq!(
            fields_with(false, || panic!("ordinary peek read per-entry metadata")),
            ""
        );
    }
    #[test]
    fn a_requested_row_reads_once_and_missing_facts_stay_unavailable() {
        let calls = std::cell::Cell::new(0);
        assert_eq!(
            fields_with(true, || {
                calls.set(calls.get() + 1);
                Some((19, 0o100644))
            }),
            r#","s":19,"p":33188"#
        );
        assert_eq!(calls.get(), 1);
        assert_eq!(fields_with(true, || None), r#","s":0,"p":0"#);
    }
    #[test]
    fn a_raw_named_row_reads_its_own_file_and_never_its_twin() {
        use flea::bytename::ExactText as _;
        use std::os::unix::ffi::OsStrExt;
        let root = crate::backend::testdir::TestDir::new("peekdetail-raw");
        let raw = std::ffi::OsStr::from_bytes(b"row-\xff");
        std::fs::write(root.path().join(raw), "raw!").unwrap();
        std::fs::write(root.path().join("row-\u{fffd}"), "the longer twin").unwrap();
        let line = fields(&root.path().to_string_lossy(), &raw.exact_text(), true);
        assert!(line.starts_with(r#","s":4,"#), "{line}");
    }
}
