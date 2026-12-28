//! What a name's extension says about a file: its icon and its Kind column.
use std::path::Path;

/// The icon name and the kind text, in one table so a row holds a byte rather than two strings.
const KINDS: &[(&str, &str)] = &[
    ("folder", "Folder"),
    ("drive", "Drive"),
    ("image", "Image"),
    ("video", "Video"),
    ("audio", "Audio"),
    ("archive", "Archive"),
    ("file-text", "PDF Document"),
    ("file-code", "Source Code"),
    ("file-text", "Text Document"),
    ("terminal", "Application"),
    ("file", "File"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind(u8);

impl Kind {
    pub const COUNT: usize = KINDS.len();
    pub const FOLDER: Self = Self(0);
    pub const DRIVE: Self = Self(1);
    const FILE: Self = Self(10);

    pub fn of(name: &str, dir: bool) -> Self {
        if dir {
            return Self::FOLDER;
        }
        // The extension is folded on the stack: a listing asks this once per drawn row, a kind sort once per file.
        let Some(ext) = Path::new(name).extension().and_then(|e| e.to_str()) else {
            return Self::FILE;
        };
        let mut folded = [0u8; 5];
        let Some(slot) = folded.get_mut(..ext.len()) else {
            return Self::FILE;
        };
        slot.copy_from_slice(ext.as_bytes());
        slot.make_ascii_lowercase();
        Self(match &*slot {
            b"png" | b"jpg" | b"jpeg" | b"gif" | b"webp" | b"bmp" | b"svg" | b"ico" | b"tif"
            | b"tiff" => 2,
            b"mp4" | b"mkv" | b"webm" | b"mov" | b"avi" => 3,
            b"mp3" | b"wav" | b"flac" | b"ogg" | b"m4a" | b"opus" => 4,
            b"zip" | b"tar" | b"gz" | b"xz" | b"7z" | b"rar" | b"zst" | b"deb" => 5,
            b"pdf" => 6,
            b"rs" | b"py" | b"js" | b"ts" | b"tsx" | b"jsx" | b"c" | b"cpp" | b"h" | b"go"
            | b"java" | b"sh" | b"ps1" | b"qml" | b"toml" | b"json" | b"yaml" | b"yml"
            | b"html" | b"css" => 7,
            b"md" | b"txt" | b"log" | b"csv" | b"ini" | b"conf" => 8,
            b"exe" | b"msi" | b"bat" | b"cmd" | b"lnk" | b"app" | b"dmg" => 9,
            _ => return Self::FILE,
        })
    }

    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// Where this kind's text falls among all of them, alphabetically.
    pub fn rank(self) -> u64 {
        const RANKS: [u8; KINDS.len()] = [5, 3, 6, 10, 2, 1, 7, 8, 9, 0, 4];
        u64::from(RANKS[self.index()])
    }

    pub fn icon(self) -> &'static str {
        KINDS[self.index()].0
    }

    pub fn text(self) -> &'static str {
        KINDS[self.index()].1
    }
}

#[cfg(test)]
#[test]
fn ranks_follow_the_text() {
    let kinds = || (0..KINDS.len()).map(|at| Kind(at as u8));
    for (a, b) in kinds().flat_map(|a| kinds().map(move |b| (a, b))) {
        assert_eq!(
            a.rank().cmp(&b.rank()),
            a.text().cmp(b.text()),
            "{a:?} {b:?}"
        );
    }
}
