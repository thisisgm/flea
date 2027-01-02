// Single-item Properties inspection: verified regular-file photo/dimension reads and non-blocking local symlink checks.
use super::super::menu_actions::Selected;
use super::super::trashmanifest::Cancellation;
use crate::json::escape;
use flea::bytename::ExactText as _;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;

pub(in crate::backend) fn single(
    item: &Selected,
    meta: &Metadata,
    cancel: &Cancellation,
) -> Result<String, String> {
    let kind = if meta.file_type().is_symlink() {
        "Symbolic link"
    } else if meta.is_dir() {
        "Directory"
    } else if meta.is_file() {
        "File"
    } else {
        "Special file"
    };
    let (target, target_exists, target_unreadable) = if meta.file_type().is_symlink() {
        match std::fs::read_link(&item.path) {
            Ok(link) => {
                cancel.note_progress();
                let exists = crate::backend::extclass::local_target_exists(&item.path);
                cancel.note_progress();
                (link.exact_text().into_owned(), exists, false)
            }
            Err(_) => {
                cancel.note_progress();
                (String::new(), None, true)
            }
        }
    } else {
        (String::new(), None, false)
    };
    let target_exists_json = match target_exists {
        Some(true) => "true",
        Some(false) => "false",
        None => "null",
    };
    let birth = crate::backend::birthtime::json(&item.path);
    cancel.note_progress();
    let tags = crate::backend::tags::names_json(&item.path);
    cancel.note_progress();
    // Only verified regular selected files are probed for photo/EXIF/dimensions; symlinks and FIFOs do 0 opens.
    let photo = if meta.is_file() {
        crate::backend::metareq::photo_json(&crate::backend::metareq::photo_verified(
            &item.path,
            (meta.dev(), meta.ino()),
            true,
        ))
    } else {
        "null".to_string()
    };
    cancel.note_progress();
    Ok(format!(
        r#""path":"{}","kind":"{}","directory":{},"symlink":{},"target":"{}","targetExists":{},"targetUnreadable":{},"bytes":{},"modified":{},"birth":{},"mode":"{:04o}","owner":"{}","uid":{},"group":"{}","gid":{},"tags":{},"photo":{}"#,
        escape(&item.path.exact_text()),
        kind,
        meta.is_dir(),
        meta.file_type().is_symlink(),
        escape(&target),
        target_exists_json,
        target_unreadable,
        meta.len(),
        meta.mtime(),
        birth,
        meta.mode() & 0o7777,
        escape(&crate::backend::owner::name(meta.uid())),
        meta.uid(),
        escape(&crate::backend::owner::group(meta.gid())),
        meta.gid(),
        tags,
        photo
    ))
}
