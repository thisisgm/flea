// Paste as links: one exclusive link per source, journaled for undo.
use super::opsreq::destdir::proved;
use super::undo::leafclaim::{self, Refused};
use super::undo::privatedir::{Kept, PrivateDir};
use super::undo::ItemIdentity;
use crate::error::{from_io, FleaError};
use std::fs::File;
use std::path::{Component, Path, PathBuf};

// What a caller says when the name no longer holds the link it placed.
pub(crate) const TAKEN: &str = "another item took the link's name";

// The Paste as leaf kind, journaled so redo recreates it.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkKind {
    Relative,
    Absolute,
    Hard,
}

// Sample input: dest "/home/gm/Pictures", source "/home/gm/a.png".
pub fn dest_path(dest: &Path, source: &Path) -> Option<PathBuf> {
    source.file_name().map(|leaf| dest.join(leaf))
}

// Sample input: dest "/a/b", source "/a/c/f.png" -> "../c/f.png".
pub fn relative_target(dest_dir: &Path, source: &Path) -> PathBuf {
    let dest_parts: Vec<Component> = dest_dir.components().collect();
    let src_parts: Vec<Component> = source.components().collect();
    let mut common = 0;
    while common < dest_parts.len()
        && common < src_parts.len()
        && dest_parts[common] == src_parts[common]
    {
        common += 1;
    }
    // Different roots cannot be relativized; the absolute source still links.
    if common == 0 {
        return source.to_path_buf();
    }
    let mut out = PathBuf::new();
    for _ in common..dest_parts.len() {
        out.push("..");
    }
    for part in src_parts.iter().skip(common) {
        out.push(part.as_os_str());
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

fn dest_dir_of(file: &Path) -> &Path {
    file.parent().unwrap_or(Path::new("/"))
}

// What a relative link in `dest_dir` says to reach the source, read before the link exists.
fn relative_text(source: &Path, dest_dir: &Path) -> Result<PathBuf, FleaError> {
    // Both folders are canonicalized but never the source leaf, so a symlink source stays the item named.
    source
        .symlink_metadata()
        .map_err(|e| from_io("link", &source.to_string_lossy(), &e))?;
    let base = match source.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(parent) => match parent.canonicalize() {
            Ok(dir) => dir.join(source.file_name().unwrap_or_default()),
            Err(_) => source.to_path_buf(),
        },
        None => source.to_path_buf(),
    };
    Ok(match dest_dir.canonicalize() {
        Ok(canonical_dest) => relative_target(&canonical_dest, &base),
        Err(_) => base,
    })
}

// A link that did not land: why, and where an unfinished one had to stay.
#[derive(Debug)]
pub(crate) struct Unplaced {
    pub error: FleaError,
    pub kept: Option<String>,
}

impl From<FleaError> for Unplaced {
    fn from(error: FleaError) -> Unplaced {
        Unplaced { error, kept: None }
    }
}

// The source a hard link was asked for, as far as it was recorded.
#[derive(Clone, Copy)]
pub(crate) enum Asked<'a> {
    // The clipboard's record: which item it was, and nothing about what it held.
    Item(&'a ItemIdentity),
    // A redo's record: its length and times too, but for the ctime, which making the link moves.
    Snapshot(&'a ItemIdentity),
}

impl Asked<'_> {
    fn is(self, made: &ItemIdentity) -> bool {
        match self {
            Asked::Item(item) => item.same_item(made),
            Asked::Snapshot(item) => item.unedited(made),
        }
    }
}

// What stops a staged link: the drive, or another item where the source was.
enum Stop {
    Drive(std::io::Error),
    Replaced,
}

// Makes the link in a private folder, reads its identity there, and only then gives it its name, so a caller
// never takes another item that holds the name for the link. `input` is the source a hard link was asked for, when
// one was recorded. The text says what a landed link left in that folder.
pub(crate) fn place(
    kind: &LinkKind,
    source: &Path,
    dest_file: &Path,
    input: Option<Asked>,
) -> Result<(ItemIdentity, Option<String>), Unplaced> {
    let failed = |e: std::io::Error| match kind {
        LinkKind::Hard if e.raw_os_error() == Some(EXDEV) => crosses_drives(source, dest_file),
        _ => link_err(dest_file, &e),
    };
    let dest_dir = dest_dir_of(dest_file);
    let text = match kind {
        LinkKind::Relative => Some(relative_text(source, dest_dir)?),
        LinkKind::Absolute => Some(source.to_path_buf()),
        LinkKind::Hard => {
            refuse_folder(source, dest_file)?;
            None
        }
    };
    let link = Staging {
        kind,
        source,
        text,
        dest_file,
        input,
    };
    let leaf = dest_file.file_name().unwrap_or_default();
    let private = PrivateDir::within(dest_dir, leaf).map_err(failed)?;
    let placed = match link.land(&private) {
        Err((Stop::Drive(e), None)) if private.crosses(&e) => {
            link.land(&private.inside().map_err(failed)?)
        }
        placed => placed,
    };
    placed.map_err(|(stop, kept)| Unplaced {
        error: match stop {
            Stop::Drive(e) => failed(e),
            Stop::Replaced => FleaError {
                where_: "link".into(),
                path: dest_file.to_string_lossy().into(),
                msg: "the link source changed before the link was made".into(),
            },
        },
        kept: kept.map(|kept| format!("the unfinished link was {kept}")),
    })
}

struct Staging<'a> {
    kind: &'a LinkKind,
    source: &'a Path,
    // What a symlink says; a hard link says nothing.
    text: Option<PathBuf>,
    dest_file: &'a Path,
    input: Option<Asked<'a>>,
}

impl Staging<'_> {
    fn land(
        &self,
        private: &PrivateDir,
    ) -> Result<(ItemIdentity, Option<String>), (Stop, Option<Kept>)> {
        let staged = private.item();
        match &self.text {
            Some(text) => std::os::unix::fs::symlink(text, &staged),
            None => std::fs::hard_link(self.source, &staged),
        }
        .map_err(|e| (Stop::Drive(e), None))?;
        let read = staged.symlink_metadata();
        // Beside a job the staged link is the second name of the one item that was compared with it.
        let admitted = |meta| proved::admitted(self.source, meta, 2);
        let ours = self.text.is_some() || read.as_ref().is_ok_and(admitted);
        let made = private
            .identify(read)
            .map_err(|(e, kept)| (Stop::Drive(e), Some(kept)))?;
        // Taken back under the same rule as a landed one, so the last name of the user's file is never the one that goes.
        let back = |stop| {
            let ours = |there: &ItemIdentity| judge(there, &made, self.source, self.kind).is_ok();
            (stop, private.discard_if(ours).err())
        };
        // The source is looked up again by the link itself, so only the link made tells which item that was.
        if !ours || (self.text.is_none() && self.input.is_some_and(|input| !input.is(&made))) {
            return Err(back(Stop::Replaced));
        }
        // A key of its own, so the steps at the link's name keep their count.
        #[cfg(test)]
        crate::backend::opsreq::destdir::test_hook::passed(
            &self.dest_file.with_extension("staged"),
        );
        let left = private
            .publish(self.dest_file)
            .map_err(|e| back(Stop::Drive(e)))?;
        #[cfg(test)]
        crate::backend::opsreq::destdir::test_hook::passed(self.dest_file);
        // sshfs shows the link under another inode once it has its name, and callers judge it by that one.
        let made = private.renumbered(&made, self.dest_file).unwrap_or(made);
        Ok((made, left))
    }
}

// Why what holds a link's name is not to be removed as that link.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Unlike {
    Changed,
    SourceGone,
    SourceReplaced,
}

impl Unlike {
    pub(crate) fn why(self) -> &'static str {
        match self {
            Unlike::Changed => "the link changed since this operation",
            Unlike::SourceGone => "the link source is gone",
            Unlike::SourceReplaced => "the link source was replaced",
        }
    }
}

// Whether `there` is the link that was made, and one whose removal leaves the source's own name.
pub(crate) fn judge(
    there: &ItemIdentity,
    made: &ItemIdentity,
    source: &Path,
    kind: &LinkKind,
) -> Result<(), Unlike> {
    const S_IFLNK: u32 = 0o120000;
    let still_link = match kind {
        LinkKind::Hard => !there.is_dir(),
        _ => there.parts().2 == S_IFLNK,
    };
    if !made.same_item(there) || !still_link {
        return Err(Unlike::Changed);
    }
    if *kind != LinkKind::Hard {
        return Ok(());
    }
    // A hard link is removed only while its source still holds the same dev and inode.
    let source = source.symlink_metadata().map_err(|_| Unlike::SourceGone)?;
    if ItemIdentity::record(&source).parts() != made.parts() {
        return Err(Unlike::SourceReplaced);
    }
    Ok(())
}

// Takes a made link back, judged once more where nobody else can reach it, and answers the folder it was in, held open.
// An error is how the claim ended and why.
pub(crate) fn take_back(
    path: &Path,
    made: &ItemIdentity,
    source: &Path,
    kind: &LinkKind,
) -> Result<(File, ItemIdentity), (Refused, Unlike)> {
    let why = std::cell::Cell::new(Unlike::Changed);
    let ours = |there: &ItemIdentity| {
        let judged = judge(there, made, source, kind);
        why.set(judged.err().unwrap_or(Unlike::Changed));
        judged.is_ok()
    };
    leafclaim::remove(path, ours).map_err(|refused| (refused, why.get()))
}

// Refused before the syscall so the sentence names the refusal, not the errno.
fn refuse_folder(source: &Path, dest_file: &Path) -> Result<(), FleaError> {
    let from = source.to_path_buf();
    let is_dir = super::iomount::call(source, &super::iomount::mount_body(), "link", move || {
        from.symlink_metadata().map(|m| m.is_dir()).unwrap_or(false)
    })
    .unwrap_or(false);
    if !is_dir {
        return Ok(());
    }
    Err(FleaError {
        where_: "link".to_string(),
        path: dest_file.to_string_lossy().to_string(),
        msg: "a hard link cannot point to a folder".to_string(),
    })
}

fn crosses_drives(source: &Path, dest_file: &Path) -> FleaError {
    let body = super::iomount::mount_body();
    let from = fs_name_in(source, &body);
    let to = fs_name_in(dest_dir_of(dest_file), &body);
    FleaError {
        where_: "link".to_string(),
        path: dest_file.to_string_lossy().to_string(),
        msg: cross_drive_sentence(&from, &to),
    }
}

// EXDEV without a libc dependency: the one errno this module names, as in four other modules.
const EXDEV: i32 = 18;

// EPERM from a link names the missing capability on linkless filesystems and stays a permission error everywhere else.
fn link_err(dest_file: &Path, e: &std::io::Error) -> FleaError {
    const EPERM: i32 = 1;
    if e.raw_os_error() == Some(EPERM) {
        let parent = dest_file.parent().unwrap_or(dest_file);
        let magic = crate::backend::fsinfo::magic_of(parent);
        if let Some(sentence) = no_links_sentence(magic) {
            return FleaError {
                where_: "link".to_string(),
                path: dest_file.to_string_lossy().to_string(),
                msg: sentence.to_string(),
            };
        }
    }
    from_io("link", &dest_file.to_string_lossy(), e)
}

// Sample input: "ext4" and "vfat" answer "a hard link cannot cross drives (ext4 to vfat)".
fn cross_drive_sentence(from: &str, to: &str) -> String {
    format!("a hard link cannot cross drives ({} to {})", from, to)
}

// Sample input: Some(vfat) answers the sentence, Some(ext4) and None answer None.
fn no_links_sentence(magic: Option<i64>) -> Option<&'static str> {
    const VFAT_MAGIC: i64 = 0x4D44;
    const EXFAT_MAGIC: i64 = 0x2011BAB0;
    match magic {
        Some(VFAT_MAGIC) | Some(EXFAT_MAGIC) => Some("this drive cannot hold links"),
        _ => None,
    }
}

// Sample input: "/run/user/1000/gvfs/smb-share:server=1,share=d" is matched by prefix on the decoded mount.
fn fs_name_in(path: &Path, mountinfo: &str) -> String {
    crate::backend::mountinfo::mount_type_in(path, mountinfo)
        .unwrap_or_else(|| "unknown".to_string())
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
