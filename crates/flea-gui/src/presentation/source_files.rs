use super::{
    Inputs, OptionalInputs, OptionalOutcome, RequiredFailure, RequiredInputs, Sources, Stamps,
    INPUT_CAP, OMARCHY_COLOURS, REQUIRED_COUNT,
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
            .filter_map(|(_, input)| DirWatch::file(input))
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

    pub(in crate::presentation) fn read_required(&self) -> Result<RequiredInputs, RequiredFailure> {
        let mut inputs = RequiredInputs::default();
        for (at, input) in inputs.0.iter_mut().enumerate() {
            *input =
                Self::read_one(&self.inputs[at]).map_err(|error| RequiredFailure { at, error })?;
        }
        Ok(inputs)
    }

    /// An unreadable desktop fallback counts as absent and cannot abort the required read.
    pub(in crate::presentation) fn read_optional(
        &self,
        mut report: impl FnMut(usize, &Path, io::Error),
    ) -> OptionalOutcome {
        let mut outcome = OptionalOutcome {
            inputs: OptionalInputs::default(),
            had_failure: false,
        };
        if !self.omarchy_dir() {
            for (at, input) in (REQUIRED_COUNT..).zip(&mut outcome.inputs.0) {
                let path = &self.inputs[at];
                match Self::read_one(path) {
                    Ok(text) => *input = text,
                    Err(error) => {
                        outcome.had_failure = true;
                        report(at, path, error);
                    }
                }
            }
        }
        outcome
    }

    /// Launch tolerates unreadable required inputs too, so there is always a snapshot.
    pub fn read_for_launch(&self) -> (Inputs, Vec<(usize, String)>) {
        let mut failures = Vec::new();
        let mut report = |at, path: &Path, error| {
            failures.push((at, format!("{}: {error}", path.display())));
        };
        let required = RequiredInputs(std::array::from_fn(|at| {
            let path = &self.inputs[at];
            Self::read_one(path)
                .map_err(|error| report(at, path, error))
                .ok()
                .flatten()
        }));
        let optional = self.read_optional(report).inputs;
        (Inputs { required, optional }, failures)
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
