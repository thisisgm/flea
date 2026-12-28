// One compress, one extract, one convert: what a delegated archive job actually does, each staged
// into a private directory and renamed into place. The wire and the request plumbing are
// archivereq.rs's job, the staging and the jail are archivework.rs's, and reading an index is
// archivelist.rs's.
use crate::backend::archive::{xz, Formats};
use crate::backend::archiveenc;
use crate::backend::archivefree;
use crate::backend::archivepass;
#[cfg(test)]
use crate::backend::archivework::run_boxed_cancellable;
use crate::backend::archivework::{
    is_empty_dir, run_boxed_cancellable_capped, Work,
};
use crate::backend::archivework::workhome;
use crate::backend::convert;
use crate::backend::opsreq::op_err;
use crate::error::{from_io, FleaError};
use flea::bytename::ExactText as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

// The sentence both the request and the job refuse a disk image extract with.
pub const DISK_IMAGE_REFUSAL: &str = "a disk image opens as a listing and is never extracted";

// The sentence an extract refuses a member with when it would land outside the folder.
pub const ESCAPE_REFUSAL: &str = "an entry in this archive would land outside its folder, so nothing was extracted";

// A password compress is a 7z job whatever the format: bsdtar writes no encryption at all.
pub struct Password<'a> {
    pub secret: &'a str,
    pub encrypt_names: bool,
}

// One archive out of a selection that all shares a parent, which is what a listing selection is.
pub fn compress(formats: &Formats, parent: &Path, names: &[String], format: &str,
                dest: &Path, cancel: &AtomicBool, password: Option<Password>) -> Result<(), FleaError> {
    compress_leaving(formats, parent, names, format, dest, cancel, password).map(|_| ())
}

// The compress the wire runs: Some names a work folder the drive would not let go, see clear.
pub(crate) fn compress_leaving(
    formats: &Formats,
    parent: &Path,
    names: &[String],
    format: &str,
    dest: &Path,
    cancel: &AtomicBool,
    password: Option<Password>,
) -> Result<Option<String>, FleaError> {
    // A quit landing between registration and this check never starts a child.
    if cancel.load(Ordering::Relaxed) {
        return Err(op_err("archive", &dest.to_string_lossy(), "cancelled"));
    }
    if password.is_some() {
        if !formats.has_7z() {
            return Err(op_err("archive", format, "a password needs 7-Zip, which is not installed"));
        }
        if format != "7z" && format != "zip" {
            return Err(op_err("archive", format, "a password needs the 7z or zip format"));
        }
        if !formats.offers(format) {
            return Err(op_err("archive", format, "no installed tool can create that format"));
        }
    }
    // A zip leaves pipes, sockets and devices out and refuses a backslash name, whichever tool writes it.
    let plan = if format == "zip" {
        Some(zipplan::plan(parent, names, cancel)?)
    } else {
        None
    };
    let (names, skipped) = plan
        .as_ref()
        .map_or((names, &[][..]), |p| (&p.names[..], &p.skipped[..]));
    let leaf = dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut work = workhome::work_for(parent, "arc", "archive", &leaf, || workhome::tree_bytes(parent, names))?;
    let staged = work.dir.join(format!("archive.{}", format));
    let target = listfile::Target { format, staged: &staged, parent, names, skipped };
    // The password arm builds its own 7z argv and runs it in the archive jail beside every other archive job.
    if let Some((password, program)) = password.zip(formats.seven_zip()) {
        let prep = listfile::prepare_password(program, &target, password.encrypt_names, &work)?;
        match archivepass::run_boxed_cancellable_password_extra(
            "archive", &leaf, (prep.inner, &prep.jail_extra), parent, &mut work, Some(password.secret), cancel,
        )? {
            None => {}
            Some(f) => return Err(op_err("archive", format, &f.message)),
        }
    } else {
        listfile::run_plain(formats, &target, &mut work, cancel)?;
    }
    if staged.symlink_metadata().is_err() {
        return Err(op_err("archive", format, "the archive tool wrote nothing"));
    }
    freename::publish(&staged, dest, Some(format), cancel, publish)?;
    Ok(clear(work))
}

// Staged like compress and convert: the tool writes into a private work directory and the finished
// tree is renamed into place, so a failed or half-done extract never leaves a partial destination.
// ExtractOutcome records whether the extract was verified against a readable index (verified = true
// vs false when the index could not be checked, so an unverified empty result is never disguised as
// a checked success), the final landed path after smart unwrap and free-name stepping (landed), and
// any work folder the drive would not let go (left).
// cancel stops the job, kills its child and publishes nothing; the Work guard drops the stage.
pub(crate) struct ExtractOutcome {
    pub verified: bool,
    pub landed: PathBuf,
    pub left: Option<String>,
}

#[cfg(test)]
pub fn extract(
    formats: &Formats,
    archive: &Path,
    dest: &Path,
    cancel: &AtomicBool,
    password: Option<&str>,
) -> Result<bool, FleaError> {
    extract_reporting(formats, archive, dest, cancel, password, None).map(|out| out.verified)
}

// Returns verification status, the actual landed path, and any work folder the drive would not let go.
pub(crate) fn extract_reporting(
    formats: &Formats,
    archive: &Path,
    dest: &Path,
    cancel: &AtomicBool,
    password: Option<&str>,
    report: Option<(usize, &std::sync::mpsc::Sender<super::opsreq::OpMsg>)>,
) -> Result<ExtractOutcome, FleaError> {
    // A disk image lists and is never extracted, so it is refused before any staging or probing.
    if Formats::is_list_only(archive) {
        return Err(op_err("archive", &archive.to_string_lossy(), DISK_IMAGE_REFUSAL));
    }
    if std::fs::metadata(archive).is_ok_and(|meta| !meta.is_file()) {
        return Err(op_err("archive", &archive.to_string_lossy(), "only regular files can be extracted"));
    }
    let leaf = archive.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if password.is_some() && !archivepass::reads_password(formats, archive) {
        return Err(op_err("archive", &leaf, archivepass::NO_PASSWORD_READER));
    }
    archivepass::refuse_line_break("archive", &leaf, password)?;
    let index = super::extractindex::read(formats, archive, password, cancel);
    if cancel.load(Ordering::Relaxed) {
        return Err(op_err("archive", &archive.to_string_lossy(), "cancelled"));
    }
    if password.is_none() {
        let needed = index
            .encrypted
            .or_else(|| archiveenc::password_needed(archive, formats, cancel));
        if cancel.load(Ordering::Relaxed) {
            return Err(op_err("archive", &archive.to_string_lossy(), "cancelled"));
        }
        if needed == Some(true) {
            return Err(op_err("archive", &leaf, archivepass::ENCRYPTED));
        }
    }
    if index.known {
        if let Some(sentence) = archivefree::check(&leaf, index.space, dest) {
            return Err(op_err("archive", &archive.to_string_lossy(), &sentence));
        }
        // A name the drive refuses or a case twin it would fold onto another fails or loses data mid-extract, so it is refused here.
        if let Some(sentence) = extractnames::refusal(index.members.keys(), &extractnames::Rules::of(dest.parent().unwrap_or(Path::new("/")))) {
            return Err(op_err("archive", &leaf, &sentence));
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(op_err("archive", &archive.to_string_lossy(), "cancelled"));
    }
    let parent = dest.parent().unwrap_or(Path::new("/"));
    let need = if index.known { index.space } else { 0 };
    let mut work = workhome::work_for(parent, "ext", "archive", &leaf, || need)?;
    let staged = work.dir.join("out");
    std::fs::create_dir(&staged).map_err(|e| from_io("archive", &staged.to_string_lossy(), &e))?;
    let argv = match password {
        Some(_) => archivepass::extract_argv(formats, archive, &staged),
        None => formats.extract_argv(archive, &staged),
    };
    let inner = match argv {
        Some(a) => a,
        None => return Err(op_err("archive", &archive.to_string_lossy(), "no installed tool can open that archive")),
    };
    // A cancel that landed while the job waited for the slot aborts before any child runs.
    if cancel.load(Ordering::Relaxed) {
        return Err(op_err("archive", &archive.to_string_lossy(), "cancelled"));
    }
    let seven = archivepass::runs_on_seven(formats, archive, password);
    let plain = if seven { None } else { xz::strip_program(&inner) };
    let mut run = |inner, index| {
        super::extractrun::run(
            super::extractrun::Command {
                inner,
                archive,
                secret: password,
                seven,
            },
            &mut work,
            cancel,
            super::extractprogress::Progress::new(index, password.is_some()),
            report,
        )
    };
    let (mut failure, mut progress) = run(inner, index)?;
    // The parallel xz failed, so bsdtar reads the archive alone and its own words reach the user.
    if let Some(plain) = plain
        && failure.as_ref().is_some_and(|f| xz::is_program_failure(&f.message))
        && !cancel.load(Ordering::Relaxed)
    {
        xz::reset_stage(&staged).map_err(|e| from_io("archive", &staged.to_string_lossy(), &e))?;
        (failure, progress) = run(plain, progress.index)?;
    }
    if let Some(f) = failure {
        let said = if seven {
            archivepass::extract_verdict(f.code, password.is_some(), || {
                archiveenc::password_needed(archive, formats, cancel)
            })
        } else {
            None
        };
        if cancel.load(Ordering::Relaxed) {
            return Err(op_err("archive", &archive.to_string_lossy(), "cancelled"));
        }
        let said = said.or_else(|| escape_refusal(&f.message));
        return Err(op_err("archive", &leaf, said.unwrap_or(&f.message)));
    }
    // compress and convert stat a path Flea never creates, so their existence check is a real test.
    // This one creates its own staging directory, so the same shape always passes. Two archives
    // legally extract to nothing: an empty one, and one whose only member is the archive root, which
    // is what `tar -c -C <empty dir> .` produces.
    // THE INVARIANT, stated before the code because three predicates in a row were each a correct
    // reaction to the counter-example in front of them and each opened a different hole: an extract
    // succeeded when everything the index said should appear in the destination did. A member
    // produces a destination entry unless it IS the destination, which is the archive root and
    // nothing else, so "./" produces none while "./a/" produces one even though both are
    // directories. Counting entries missed the root; counting files missed nested directories.
    let mut verified = true;
    if is_empty_dir(&staged) {
        match progress.index.known.then_some(progress.index.total) {
            // The index named something and nothing arrived: the tool exited 0 having written nothing.
            Some(n) if n > 0 => {
                return Err(op_err("archive", &archive.to_string_lossy(), "the archive tool wrote nothing"));
            }
            // Nothing to extract, so an empty destination is the correct result.
            Some(_) => {}
            // The index could not be read, so this cannot be judged. Refusing would punish the
            // operator for Flea's own verification failing, including for our own deadline, and an
            // unverifiable check is not evidence of failure. It is published and SAID to be
            // unverified, because a success nobody checked must not read as one that was checked.
            // corner: a tool that lies AND an unreadable index at once publishes an empty directory.
            None => verified = false,
        }
    }
    // A cancel during the index read still discards; a cancelled job publishes nothing.
    if cancel.load(Ordering::Relaxed) {
        return Err(op_err("archive", &archive.to_string_lossy(), "cancelled"));
    }
    if let Some((id, tx)) = report {
        progress.sample(&staged, id, tx, true);
    }
    let (source, target) = freename::unwrap_single_dir(&staged, archive, parent)
        .unwrap_or_else(|| (staged.clone(), dest.to_path_buf()));
    let landed = freename::publish(&source, &target, None, cancel, publish)?;
    Ok(ExtractOutcome {
        verified,
        landed,
        left: clear(work),
    })
}

// Sample: "../../escape-dotdot.txt: Path contains '..': Unknown error -1".
// bsdtar's secure extract refuses a "../" member and one written through a link the archive made.
fn escape_refusal(message: &str) -> Option<&'static str> {
    (message.contains("Path contains '..'") || message.contains("Cannot extract through symlink"))
        .then_some(ESCAPE_REFUSAL)
}

// Issue 370: a stage workhome kept off a copy-fallback mount crosses a filesystem, so it lands by the exclusive copy, which the cancel stops.
fn publish(staged: &Path, dest: &Path, cancel: &AtomicBool) -> Result<(), FleaError> {
    crate::backend::opsreq::destdir::proved::steady().map_err(|why| op_err("archive", &dest.to_string_lossy(), &why))?;
    match crate::backend::renamecompat::rename_cancellable(staged, dest, cancel) {
        // The copy landed whole and flushed and only the stage would not go: that is clear's to retry, not a failed job.
        Err(error) if error.where_ == crate::backend::renamecompat::KEPT => Ok(()),
        outcome => outcome,
    }
}

// rclone refuses a folder's rmdir while its upload is still pending, then allows it, so a busy work folder is tried again.
const CLEAR_PAUSES_MS: [u64; 7] = [0, 50, 100, 200, 400, 800, 1600];

// The work folder after a published result; Some is its path when the drive still would not let it go.
fn clear(mut work: Work) -> Option<String> {
    work.keep();
    for pause in CLEAR_PAUSES_MS {
        std::thread::sleep(std::time::Duration::from_millis(pause));
        match std::fs::remove_dir_all(&work.dir) {
            Ok(()) => return None,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(_) => {}
        }
    }
    Some(work.dir.exact_text().into_owned())
}

#[cfg(test)]
pub fn convert_one(input: &Path, dest: &Path, strip: bool, cancel: &AtomicBool) -> Result<(), FleaError> {
    convert_leaving(input, dest, strip, cancel).map(|_| ())
}

// The convert the wire runs: Some names a work folder the drive would not let go, see clear.
pub(crate) fn convert_leaving(
    input: &Path,
    dest: &Path,
    strip: bool,
    cancel: &AtomicBool,
) -> Result<Option<String>, FleaError> {
    if dest.symlink_metadata().is_ok() {
        return Err(op_err("convert", &dest.to_string_lossy(), "that destination already exists"));
    }
    // Absolute, so ImageMagick can never read the input as an option (a file named "-write ...").
    // The staged destination is already absolute under the work directory beside dest.
    let input = std::fs::canonicalize(input).map_err(|e| from_io("convert", &input.to_string_lossy(), &e))?;
    let input = input.as_path();
    // A quit sets this flag; the converter keeps its CPU cap on the cancellable runner.
    if cancel.load(Ordering::Relaxed) {
        return Err(op_err("convert", &dest.to_string_lossy(), "cancelled"));
    }
    let parent = dest.parent().unwrap_or(Path::new("/"));
    let name = dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut work = workhome::work_for(parent, "cvt", "convert", &name, || workhome::files_bytes(&[input.to_path_buf()]))?;
    let staged = work.dir.join(dest.file_name().unwrap_or_default());
    run_boxed_cancellable_capped("convert", convert::argv(input, &staged, strip), input, &mut work, cancel)?;
    if staged.symlink_metadata().is_err() {
        return Err(op_err("convert", &name, "the converter wrote nothing"));
    }
    publish(&staged, dest, cancel)?;
    Ok(clear(work))
}

// A compress names absolute paths, which all share a parent because a selection comes from one
// listing; the parent and the relative names are derived here rather than sent twice on the wire.
pub fn split_paths(paths: &[String]) -> Option<(PathBuf, Vec<String>)> {
    let first = flea::bytename::view(paths.first()?);
    let first = &*first;
    let parent = first.parent()?.to_path_buf();
    let mut names = Vec::with_capacity(paths.len());
    for p in paths {
        let path = flea::bytename::view(p);
        let path = &*path;
        // A path from another directory would be stored under a name that is not its own, so it is refused.
        if path.parent() != Some(parent.as_path()) {
            return None;
        }
        names.push(path.file_name()?.exact_text().to_string());
    }
    Some((parent, names))
}

#[path = "archivelistfile.rs"]
pub(crate) mod listfile;
#[path = "archivezip.rs"]
pub(crate) mod zipplan;
#[path = "extractnames.rs"]
mod extractnames;

#[path = "archivename.rs"]
pub(crate) mod freename;

#[cfg(test)]
#[path = "archiveops_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "archiveopscancel_tests.rs"]
mod cancel_tests;

#[cfg(test)]
#[path = "archiveopsrclone_tests.rs"]
mod rclone_tests;

#[cfg(test)]
#[path = "archivepassword_tests.rs"]
mod password_tests;

#[cfg(test)]
#[path = "archiveleft_tests.rs"]
mod left_tests;

#[cfg(test)]
#[path = "archivefreename_tests.rs"]
mod free_name_tests;

#[cfg(test)]
#[path = "archiveunwrap_tests.rs"]
mod unwrap_tests;

#[cfg(test)]
#[path = "archivelistfile_tests.rs"]
mod listfile_tests;
