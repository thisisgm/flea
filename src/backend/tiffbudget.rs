//! Records the shared TIFF decode-budget refusal in the thumbnail cache.
use super::{
    aliases::Aliases,
    thumbcache::uri_for,
    thumbs::{record_failure_for, Job, Tables},
};

// False only for a TIFF over budget, after its fail marker is written; anything unreadable is left to the decoder.
pub(crate) fn admit(tables: &Tables, job: &Job) -> bool {
    if !image_mime(&tables.aliases, &job.mime) || flea::tiffbudget::admit(&job.path) {
        return true;
    }
    record_failure_for(
        &tables.cache,
        &uri_for(&job.path),
        job.mtime,
        tables.specs.fingerprint(),
        job.trash_identity.as_deref(),
    );
    false
}

// Only image types are opened here: image helpers sniff TIFF magic under other extensions, while videos and documents pay no read.
pub(crate) fn image_mime(aliases: &Aliases, mime: &str) -> bool {
    aliases
        .canonical(mime)
        .get(..6)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("image/"))
}

#[cfg(test)]
#[path = "tiffbudget_tests.rs"]
mod tests;
