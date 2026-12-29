use super::{
    FileStamp, FontconfigScan, FontconfigStamps, Inputs, OptionalInputs, OptionalOutcome,
    RequiredFailure, RequiredInputs, Sources, Stamp, Stamps, INPUT_CAP, OMARCHY_COLOURS,
    REQUIRED_COUNT,
};
use crate::presentation::wake::DirWatch;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::{
    ffi::OsStr,
    fs::{self, Metadata},
    io::{self, Read},
    path::{Path, PathBuf},
};

pub(super) const FONTCONFIG_DROPIN_CAP: usize = 256;

#[derive(Default)]
pub(super) struct FontconfigPaths {
    files: Vec<PathBuf>,
    dropins: Vec<PathBuf>,
    system_files: Vec<PathBuf>,
    system_dropins: Vec<PathBuf>,
    pub override_file: Option<PathBuf>,
    pub override_path_set: bool,
}

impl FontconfigPaths {
    pub fn new(home: &Path, config: &Path) -> Self {
        Self {
            files: vec![
                config.join("fontconfig/fonts.conf"),
                home.join(".fonts.conf"),
            ],
            dropins: vec![config.join("fontconfig/conf.d"), home.join(".fonts.conf.d")],
            system_files: Vec::new(),
            system_dropins: Vec::new(),
            override_file: None,
            override_path_set: false,
        }
    }

    pub fn set_system_defaults(&mut self) {
        self.system_files = vec![
            PathBuf::from("/etc/fonts/fonts.conf"),
            PathBuf::from("/etc/fonts/local.conf"),
        ];
        self.system_dropins = vec![PathBuf::from("/etc/fonts/conf.d")];
    }

    #[cfg(test)]
    pub fn set_system_paths(&mut self, files: Vec<PathBuf>, dropins: Vec<PathBuf>) {
        self.system_files = files;
        self.system_dropins = dropins;
    }

    fn files(&self) -> impl Iterator<Item = &PathBuf> {
        self.files
            .iter()
            .chain(self.override_file.iter().filter(|path| path.is_absolute()))
    }

    fn scan(&self) -> FontconfigScan {
        let user = scan_group(self.files(), &self.dropins, true);
        let system = scan_group(self.system_files.iter(), &self.system_dropins, false);
        FontconfigScan {
            stamps: FontconfigStamps {
                files: user.files,
                dropin_dirs: user.dropin_dirs,
                system_files: system.files,
                system_dropin_dirs: system.dropin_dirs,
            },
            links: user.links,
            overflow: user.overflow || system.overflow,
        }
    }
}

struct GroupScan {
    files: Vec<(PathBuf, FileStamp)>,
    dropin_dirs: Vec<Stamp>,
    links: Vec<PathBuf>,
    overflow: bool,
}

fn scan_group<'a>(
    base_files: impl Iterator<Item = &'a PathBuf>,
    dropin_paths: &[PathBuf],
    track_links: bool,
) -> GroupScan {
    let dropin_dirs = dropin_paths
        .iter()
        .map(|dir| fs::metadata(dir).ok().map(|meta| stamp(&meta)))
        .collect();
    let mut scanned = 0;
    let dropins = dropin_paths
        .iter()
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flatten()
        .take(FONTCONFIG_DROPIN_CAP)
        .inspect(|_| scanned += 1)
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension() == Some(OsStr::new("conf")));
    let mut files: Vec<_> = base_files
        .filter_map(|path| {
            let meta = fs::metadata(path).ok()?;
            meta.is_file().then(|| (path.clone(), stamp(&meta)))
        })
        .collect();
    let mut links = Vec::new();
    for path in dropins {
        let Ok(mut meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            if track_links {
                links.push(path.clone());
            }
            let Ok(target) = fs::metadata(&path) else {
                continue;
            };
            meta = target;
        }
        if meta.is_file() {
            files.push((path, stamp(&meta)));
        }
    }
    files.sort_unstable();
    links.sort_unstable();
    // At the cap, another read would be needed to distinguish exhaustion from truncation.
    GroupScan {
        files,
        dropin_dirs,
        links,
        overflow: scanned == FONTCONFIG_DROPIN_CAP,
    }
}

fn stamp(meta: &Metadata) -> FileStamp {
    #[cfg(unix)]
    {
        (
            meta.dev(),
            meta.ino(),
            meta.size(),
            meta.mtime(),
            meta.mtime_nsec(),
            meta.ctime(),
            meta.ctime_nsec(),
            meta.mode(),
        )
    }
    #[cfg(not(unix))]
    {
        let d = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .unwrap_or_default();
        (
            0,
            0,
            meta.len(),
            d.as_secs() as i64,
            d.subsec_nanos() as i64,
            0,
            0,
            0o644,
        )
    }
}

impl Sources {
    /// Also watches the parent of the theme directory, where Omarchy swaps it.
    pub fn dirs(&self, links: &[PathBuf]) -> Vec<DirWatch> {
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
        dirs.extend(self.fontconfig.dropins.iter().cloned().map(DirWatch::from));
        dirs.extend(
            self.fontconfig
                .files()
                .chain(links)
                .map(PathBuf::as_path)
                .filter_map(DirWatch::file),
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
    #[cfg(test)]
    pub fn read_for_launch(&self) -> (Inputs, Vec<(usize, String)>) {
        self.read_for_launch_with_fontconfig(self.fontconfig.scan())
    }

    /// Launch path reusing an already-taken fontconfig scan to avoid scanning conf.d twice.
    pub(in crate::presentation) fn read_for_launch_with_fontconfig(
        &self,
        fontconfig: FontconfigScan,
    ) -> (Inputs, Vec<(usize, String)>) {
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
        (
            Inputs {
                required,
                optional,
                fontconfig,
            },
            failures,
        )
    }

    /// What identifies each input without reading it, so an unchanged input costs one stat and no probe.
    pub fn stamps(&self) -> Stamps {
        let omarchy_dir = self.omarchy_dir();
        Stamps {
            files: std::array::from_fn(|at| {
                if !Self::active(at, omarchy_dir) {
                    return None;
                }
                fs::metadata(&self.inputs[at]).ok().map(|meta| stamp(&meta))
            }),
            fontconfig: self.fontconfig.scan(),
        }
    }
}
