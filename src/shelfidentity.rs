// Which file a shelf row stands for, as text the card holds and hands back: Move to Trash takes the
// file that was listed, and another one found at the same path is refused.
use crate::backend::menu_actions::Selected;
use crate::backend::undo::ItemIdentity;
use flea::bytename::text_path;
use std::path::{Path, PathBuf};

// The last word of `flea shelf captures` and `downloads` that puts an identity on each line. A plugin
// copied by an older Flea never says it, so the lines it reads keep the shape it knows.
const ASKED: &str = "--identity";
// The first word of `flea shelf trash` that says an identity stands before each path.
pub const LISTED: &str = "--listed";
// What a path that names nothing answers with, and no file is ever this one.
const NONE: &str = "none";

pub fn asked(rest: &[String]) -> bool {
    rest.last().is_some_and(|word| word == ASKED)
}

// Sample output: "66306:131:32768:1766604000:12", the device, inode, kind and birth time. A recreated
// file can take the old inode, which only the birth time tells; a disk that keeps none ends at the kind.
pub fn token(path: &Path) -> String {
    let Ok(item) = ItemIdentity::inspect(path) else { return NONE.to_string() };
    let (dev, ino, kind) = item.parts();
    match item.born() {
        Some((secs, nanos)) => format!("{dev}:{ino}:{kind}:{secs}:{nanos}"),
        None => format!("{dev}:{ino}:{kind}"),
    }
}

// The same text read back as the item the Trash must still find there. Contents are not part of it, so a
// download that is still being written can be trashed.
pub fn listed(path: PathBuf, token: &str) -> Option<Selected> {
    let fields: Vec<u64> = token.split(':').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    let (dev, ino, kind, born) = match fields[..] {
        [dev, ino, kind] => (dev, ino, kind, None),
        [dev, ino, kind, secs, nanos] => (dev, ino, kind, Some((secs, u32::try_from(nanos).ok()?))),
        _ => return None,
    };
    let item = ItemIdentity::from_parts(dev, ino, u32::try_from(kind).ok()?, 0, (0, 0), (0, 0), born);
    Some(Selected::retry_item(path, item))
}

// One line of a listing. Sample output: "1757890932000 66306:131:32768 /home/gm/Downloads/a.zip".
pub fn line(mtime_ms: u64, path: &str, asked: bool) -> String {
    if asked {
        format!("{} {} {}", mtime_ms, token(&text_path(path)), path)
    } else {
        format!("{} {}", mtime_ms, path)
    }
}

// flea shelf identity <path>...: one line per path in the order asked, which is how the card tells them apart.
pub fn command(rest: &[String]) -> i32 {
    if rest.is_empty() {
        eprintln!("flea: shelf identity takes at least one path");
        return 2;
    }
    for path in rest {
        println!("{}", token(&text_path(path)));
    }
    0
}

#[cfg(test)]
#[path = "shelfidentity_tests.rs"]
mod tests;
