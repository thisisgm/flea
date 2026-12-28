// The marker of a folder lent its write bit. It is durable in the quarantine before the bit is set and goes once the bit is off on the disk, so recovery takes back only what Flea lent.
use super::*;
use super::super::recovery::mount_view::MountView;

// Sample marker: "lent-72-1788861600000000000", the offset of the folder's record in the reviewed tree, then the folder's birth time in nanoseconds.
const PREFIX: &str = "lent-";
// Without a birth time a folder cannot be told from a later one on its inode, so recovery leaves its mode alone.
const UNKNOWN: &str = "unknown";

fn born(folder: &Metadata) -> Option<String> {
    let born = folder.created().ok()?;
    let since = born.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(since.as_nanos().to_string())
}

pub(super) fn name(at: u64, folder: &Metadata) -> OsString {
    let born = born(folder);
    format!("{PREFIX}{at}-{}", born.as_deref().unwrap_or(UNKNOWN)).into()
}
fn parse(name: &OsStr) -> Option<(u64, &str)> {
    let (at, born) = name.to_str()?.strip_prefix(PREFIX)?.split_once('-')?;
    Some((at.parse().ok()?, born))
}

pub(super) fn leave(quarantine: &File, marker: &OsStr) -> std::io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(fd_path(quarantine, marker))?;
    quarantine.sync_all().inspect_err(|_| {
        let _ = remove_at(quarantine, marker, false);
    })
}

// Takes the bit off the folder a marker names, when the lent bit is the only difference from its review.
fn take_back(
    dir: &File,
    reviewed: &Identity,
    marked: &str,
    (view, moved): (&MountView, bool),
) -> Result<(), Refusal> {
    let lent = Identity {
        mode: reviewed.mode | OWNER_WRITE,
        ..reviewed.clone()
    };
    let now = dir.metadata().changed("Lent Trash folder unreadable")?;
    if born(&now).as_deref() != Some(marked) {
        return Ok(());
    }
    if lent.matches_survivor(&view.read(moved, &lent, Identity::of(&now))) {
        chmod(dir, reviewed.mode).changed("Could not put a Trash folder's mode back")?;
    }
    // An earlier try may have put the mode back without reaching the disk, so the sync does not depend on the chmod.
    sync_restored(dir).changed("Could not flush a restored Trash folder")
}

// Replay compares reviewed modes, so a folder a crash left lent goes back first. Without its marker no mode changes.
pub(in crate::backend::trashdelete) fn take_back_all(
    records: &Records,
    tree_start: u64,
    quarantine: &File,
    source: (&File, &OsStr),
    view: &MountView,
) -> Result<(), Refusal> {
    let mut markers = Vec::new();
    for entry in std::fs::read_dir(fd_path(quarantine, OsStr::new(".")))
        .changed("Recovery quarantine unreadable")?
    {
        let marker = entry.changed("Recovery quarantine unreadable")?.file_name();
        if let Some((at, born)) = parse(&marker) {
            markers.push((at, born.to_owned(), marker));
        }
    }
    // Saved nodes are breadth-first, so larger offsets are deeper folders and go back before their ancestors.
    markers.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.2.cmp(&right.2)));
    for (at, born, marker) in markers {
        let mut offset = tree_start
            .checked_add(at)
            .changed("Invalid recovery marker offset.")?;
        let record = records
            .next(&mut offset)
            .changed("Recovery record unreadable")?
            .changed("Recovery marker has no review record.")?;
        let node = Node::decode(&record)?;
        // A lent folder is claimed as an entry, inside the claimed item, or still in the item at its source.
        let claimed = OsString::from(format!("entry-{at}"));
        let places = [
            (quarantine, claimed.as_os_str(), Path::new("")),
            (quarantine, OsStr::new("payload"), &node.relative),
            (source.0, source.1, &node.relative),
        ];
        for (place, (base, root, relative)) in places.into_iter().enumerate() {
            if let Some(folder) = optional_dir_at(base, root, relative)? {
                take_back(&folder, &node.identity, &born, (view, place < 2))?;
            }
        }
        remove_at(quarantine, &marker, false).changed("Could not clear a recovery marker")?;
    }
    Ok(())
}
