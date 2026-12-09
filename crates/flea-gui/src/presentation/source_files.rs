use super::{
    Inputs, Sources, Stamps, GTK_CSS, INPUT_CAP, KDE_GLOBALS, OMARCHY_COLOURS, USER_COLORS,
};
use crate::presentation::wake::DirWatch;
use std::{
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::Path,
};

impl Sources {
    /// Also watches the parent of the theme directory, where Omarchy swaps it.
    pub fn dirs(&self) -> Vec<DirWatch> {
        let omarchy_dir = self.omarchy_dir();
        let mut dirs: Vec<_> = self
            .inputs
            .iter()
            .enumerate()
            .filter(|(at, input)| Self::active(*at, omarchy_dir) && !input.as_os_str().is_empty())
            .filter_map(|(at, input)| {
                Some(DirWatch {
                    dir: input.parent()?.into(),
                    filter: matches!(at, KDE_GLOBALS | USER_COLORS)
                        .then(|| input.file_name().map(ToOwned::to_owned))
                        .flatten(),
                })
            })
            .collect();
        dirs.extend(
            self.inputs[OMARCHY_COLOURS]
                .parent()
                .and_then(Path::parent)
                .map(|dir| DirWatch {
                    dir: dir.into(),
                    filter: None,
                }),
        );
        dirs.sort();
        dirs.dedup();
        dirs
    }

    pub(super) fn read_one(path: &Path) -> io::Result<Option<String>> {
        let mut text = String::new();
        let file = match flea::backend::regfile::open_if_regular(path, 0) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        file.take(INPUT_CAP as u64 + 1).read_to_string(&mut text)?;
        if text.len() > INPUT_CAP {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "presentation input exceeds 64 KiB",
            ));
        }
        Ok(Some(text))
    }

    /// A failed GTK fallback counts as absent. Other input failures keep the last complete snapshot.
    pub fn read(
        &self,
        mut report_optional: impl FnMut(usize, &Path, io::Error),
    ) -> io::Result<Inputs> {
        let mut inputs: Inputs = std::array::from_fn(|_| None);
        let omarchy_dir = self.omarchy_dir();
        for (at, (path, input)) in self.inputs.iter().zip(&mut inputs).enumerate() {
            if !Self::active(at, omarchy_dir) {
                continue;
            }
            match Self::read_one(path) {
                Ok(text) => *input = text,
                Err(error) if at >= GTK_CSS => report_optional(at, path, error),
                Err(error) => return Err(error),
            }
        }
        Ok(inputs)
    }

    /// The launch read: an input that cannot be read counts as absent and is reported, never refused.
    pub fn read_for_launch(&self) -> (Inputs, Vec<(usize, String)>) {
        let mut inputs = std::array::from_fn(|_| None);
        let mut failures = Vec::new();
        let omarchy_dir = self.omarchy_dir();
        for (at, (path, input)) in self.inputs.iter().zip(&mut inputs).enumerate() {
            if !Self::active(at, omarchy_dir) {
                continue;
            }
            match Self::read_one(path) {
                Ok(text) => *input = text,
                Err(error) => failures.push((at, format!("{}: {error}", path.display()))),
            }
        }
        (inputs, failures)
    }

    /// What identifies each input without reading it, so an unchanged input costs one stat and no probe.
    pub fn stamps(&self) -> Stamps {
        let omarchy_dir = self.omarchy_dir();
        std::array::from_fn(|at| {
            if !Self::active(at, omarchy_dir) {
                return None;
            }
            let meta = std::fs::metadata(&self.inputs[at]).ok()?;
            Some((
                meta.dev(),
                meta.ino(),
                meta.size(),
                meta.mtime(),
                meta.mtime_nsec(),
                meta.ctime(),
                meta.ctime_nsec(),
                meta.mode(),
            ))
        })
    }
}
