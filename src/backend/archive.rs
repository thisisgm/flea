// Which archive formats this box can actually write and read, probed once at startup, and the argv
// each tool needs. The jobs themselves are archiveops.rs and reading an index is archivelist.rs.
use crate::backend::archivespec::{seven_spec, tar_spec, ListSpec};
use flea::bytename::ExactText as _;
use std::path::Path;

#[cfg(test)]
const BSDTAR: &str = "bsdtar";
#[cfg(test)]
const SEVENZIP: &str = "7z";

// The formats bsdtar writes on this box, in the order the submenu offers them.
const TAR_FORMATS: &[&str] = &["zip", "tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst"];
const SEVENZIP_FORMAT: &str = "7z";
const ZIP_FORMAT: &str = "zip";
// 7z stores a symbolic link as a link instead of following it.
pub(crate) const STORE_LINKS: &str = "-snl";
// 7z writes a .zip rather than its own format.
pub(crate) const ZIP_TYPE: &str = "-tzip";

// Either tool reads a .zip and a .rar, which is what a 7z-only box can still extract.
const ZIP_SUFFIXES: &[&str] = &[".zip", ".rar"];
const ZIP_SUFFIX: &str = ".zip";
// Tar stays on bsdtar: `7z x` on a .tar.gz writes the inner .tar, not the files.
const TAR_SUFFIXES: &[&str] = &[".tar.zst", ".tar.bz2", ".tar.gz", ".tar.xz", ".tgz", ".tar"];
// Packages and disk images read through 7z, or bsdtar where 7z is missing except an AppImage; longest form first.
const SEVEN_SUFFIXES: &[&str] = &[".appimage", ".cpio", ".cab", ".jar", ".apk", ".rpm", ".deb", ".iso"];
// A type-2 AppImage is an ELF stub on a squashfs image, which only 7z reads.
const SQUASHFS_SUFFIX: &str = ".appimage";
// A disk image lists only: extracting one builds no argv, so the client never starts a job for it.
const LIST_ONLY_SUFFIXES: &[&str] = &[".iso"];

// Which program reads one archive, decided from the name's own extension and what this box has.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Reader {
    Bsdtar,
    SevenZip,
}

pub struct Formats {
    names: Vec<String>,
    bsdtar: Option<String>,
    seven_zip: Option<String>,
    // Test seam: with the probe set, compress() itself runs the RLIMIT_CPU check (see K1).
    #[cfg(test)]
    probe: bool,
    // Test seam: with the block set, compress() itself runs a tool that stays alive to be cancelled.
    #[cfg(test)]
    block: bool,
    // Test seam: stand-in argvs for the 7z probe and the extract, and a count of the index listings asked for.
    #[cfg(test)]
    stub: Option<Stub>,
}

#[cfg(test)]
struct Stub {
    technical: Vec<String>,
    first_technical: std::sync::Mutex<Option<Vec<String>>>,
    technical_calls: std::sync::atomic::AtomicUsize,
    extract: Vec<String>,
    indexed: std::sync::atomic::AtomicUsize,
}

impl Formats {
    pub fn probe() -> Formats {
        Self::with_tools(
            super::sandbox::programs::bsdtar().map(|path| path.exact_text().into_owned()),
            super::sandbox::programs::seven_zip().map(|path| path.exact_text().into_owned()),
        )
    }

    // Nothing writes rar here: WinRAR's own tool is the only thing on Linux that does, it is not free
    // software and it is in no Arch repository, so the compress submenu cannot offer it. Reading one
    // is separate and needs neither that tool nor a flag, see extract_argv below.
    #[cfg(test)]
    pub fn from_tools(have_bsdtar: bool, have_7z: bool) -> Formats {
        Self::with_tools(
            have_bsdtar.then(|| BSDTAR.to_string()),
            have_7z.then(|| SEVENZIP.to_string()),
        )
    }

    fn with_tools(bsdtar: Option<String>, seven_zip: Option<String>) -> Formats {
        let mut names = Vec::new();
        if bsdtar.is_some() {
            names.extend(TAR_FORMATS.iter().map(|s| s.to_string()));
        }
        if seven_zip.is_some() {
            names.push(SEVENZIP_FORMAT.to_string());
        }
        Formats {
            names,
            bsdtar,
            seven_zip,
            #[cfg(test)]
            probe: false,
            #[cfg(test)]
            block: false,
            #[cfg(test)]
            stub: None,
        }
    }

    // A Formats whose compressor is the RLIMIT_CPU probe, so the uncapped-jail pin drives compress() itself.
    #[cfg(test)]
    pub fn test_probe() -> Formats {
        Self {
            names: vec!["zip".to_string()],
            probe: true,
            ..Self::with_tools(Some(BSDTAR.to_string()), None)
        }
    }

    // A Formats whose compressor blocks until killed, so a mid-run cancel always has a live child.
    #[cfg(test)]
    pub fn test_block() -> Formats {
        Self {
            names: vec!["zip".to_string()],
            block: true,
            ..Self::with_tools(Some(BSDTAR.to_string()), None)
        }
    }

    // A 7z-only Formats whose probe listing and extract are the given argvs, so a cancel can land on a live probe.
    #[cfg(test)]
    pub fn test_stub(technical: Vec<String>, extract: Vec<String>) -> Formats {
        let stub = Stub {
            technical,
            extract,
            indexed: std::sync::atomic::AtomicUsize::new(0),
            first_technical: std::sync::Mutex::new(None),
            technical_calls: std::sync::atomic::AtomicUsize::new(0),
        };
        Formats {
            names: vec![SEVENZIP_FORMAT.to_string()],
            bsdtar: None,
            seven_zip: Some(SEVENZIP.to_string()),
            probe: false,
            block: false,
            stub: Some(stub),
        }
    }

    // A fast initial index leaves the later encryption probe available for a targeted cancellation.
    #[cfg(test)]
    pub fn test_initial_index(self, argv: Vec<String>) -> Self {
        *self.stub.as_ref().unwrap().first_technical.lock().unwrap() = Some(argv);
        self
    }

    #[cfg(test)]
    pub fn technical_indexed(&self) -> usize {
        self.stub.as_ref().map_or(0, |s| {
            s.technical_calls.load(std::sync::atomic::Ordering::Relaxed)
        })
    }

    // How many index listings the stubbed Formats was asked for.
    #[cfg(test)]
    pub fn indexed(&self) -> usize {
        self.stub.as_ref().map_or(0, |s| s.indexed.load(std::sync::atomic::Ordering::Relaxed))
    }

    // Exactly the table, which is what the compress submenu draws; an empty one self-hides the entry.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn offers(&self, format: &str) -> bool {
        self.names.iter().any(|n| n == format)
    }

    // A password is a 7z job whatever the format: bsdtar writes no encryption, so the With-password row hides where 7z is missing.
    pub fn has_7z(&self) -> bool {
        self.seven_zip.is_some()
    }

    pub(crate) fn seven_zip(&self) -> Option<&str> { self.seven_zip.as_deref() }
    pub(crate) fn bsdtar(&self) -> Option<&str> { self.bsdtar.as_deref() }
    #[cfg(test)]
    pub(crate) fn has_compress_seam(&self) -> bool { self.block || self.probe }

    // bsdtar's -a picks the compression from the destination's own extension, so one argv covers
    // every tar flavour, and zip on a box without 7z; 7z is its own tool and its own shape.
    // corner: bsdtar reads -C positionally, so it has to precede the names it applies to. Putting it
    // after them archives nothing, prints "Cannot stat" per name, and still leaves an empty archive.
    pub fn compress_argv(&self, format: &str, dest: &Path, parent: &Path, names: &[String]) -> Option<Vec<String>> {
        if !self.offers(format) {
            return None;
        }
        // Test seam: with the block set, the compressor stays alive until the cancel stops it.
        #[cfg(test)]
        if self.block {
            return Some(vec!["/usr/bin/sleep".to_string(), "30".to_string()]);
        }
        // Test seam: with the probe set, the compressor is the RLIMIT_CPU probe.
        #[cfg(test)]
        if self.probe {
            return Some(vec!["/usr/bin/python3".to_string(), "-c".to_string(),
                "import resource,sys; open(sys.argv[1],'wb').write(b'probe'); sys.exit(0 if resource.getrlimit(resource.RLIMIT_CPU)[0]==resource.RLIM_INFINITY else 1)".to_string(),
                dest.exact_text().to_string()]);
        }
        let mut a: Vec<String> = Vec::with_capacity(names.len() + 9);
        if self.seven_writes(format) {
            a.push(self.seven_zip()?.to_string());
            a.push("a".to_string());
            a.push("-bd".to_string());
            // A selected name is taken literally, so a * or ? in one never widens into a wildcard.
            a.push("-spd".to_string());
            // A link is stored as a link, as bsdtar does; followed, a dangling one fails the whole archive.
            a.push(STORE_LINKS.to_string());
            if format == ZIP_FORMAT {
                a.push(ZIP_TYPE.to_string());
            }
            a.push(dest.exact_text().to_string());
            // 7z stores the basename of an absolute path, so it needs no working-directory flag.
            a.extend(
                names
                    .iter()
                    .map(|n| parent.join(n).exact_text().to_string()),
            );
            return Some(a);
        }
        a.push(self.bsdtar.clone()?);
        a.push("-a".to_string());
        a.push("-c".to_string());
        a.push("-f".to_string());
        a.push(dest.exact_text().to_string());
        a.push("-C".to_string());
        a.push(parent.exact_text().to_string());
        // bsdtar reads an @ operand as an archive to copy in even after --, so members go as ./name and -s strips ./ (S spares link targets).
        a.push("-s".to_string());
        a.push(",^\\./,,S".to_string());
        // A member beginning with a dash would be a bsdtar option (--use-compress-program runs a program), so -- ends them as trash.rs does.
        a.push("--".to_string());
        a.extend(names.iter().map(|n| format!("./{n}")));
        Some(a)
    }

    // A zip goes to 7z when it is installed: its deflate runs on every core, where bsdtar's runs on one.
    pub fn seven_writes(&self, format: &str) -> bool {
        format == SEVENZIP_FORMAT || (format == ZIP_FORMAT && self.has_7z())
    }

    // The one reader choice, shared by extract_argv and list_argv; None when no tool reads it.
    pub fn reader_for(&self, archive: &Path) -> Option<Reader> {
        let name = archive.to_string_lossy().to_lowercase();
        let have_bsdtar = self.bsdtar.is_some();
        if name.ends_with(".7z") {
            return self.has_7z().then_some(Reader::SevenZip);
        }
        if ZIP_SUFFIXES.iter().any(|suffix| name.ends_with(*suffix)) {
            if have_bsdtar {
                // A rar prefers 7z's reference reader; a zip stays with libarchive where it was.
                return Some(if name.ends_with(".rar") && self.has_7z() {
                    Reader::SevenZip
                } else {
                    Reader::Bsdtar
                });
            }
            return self.has_7z().then_some(Reader::SevenZip);
        }
        if TAR_SUFFIXES.iter().any(|suffix| name.ends_with(*suffix)) {
            return have_bsdtar.then_some(Reader::Bsdtar);
        }
        if SEVEN_SUFFIXES.iter().any(|suffix| name.ends_with(*suffix)) {
            // libarchive has no squashfs reader, so an AppImage waits for 7z instead of failing in bsdtar.
            let libarchive_reads = have_bsdtar && !name.ends_with(SQUASHFS_SUFFIX);
            return if self.has_7z() {
                Some(Reader::SevenZip)
            } else {
                libarchive_reads.then_some(Reader::Bsdtar)
            };
        }
        // An unrecognised name keeps the libarchive attempt; the client only asks about the classes above.
        have_bsdtar.then_some(Reader::Bsdtar)
    }

    // The zip-class bit the client's Extract row reads; see formats_line in archivereq.rs.
    pub fn zip_readable(&self) -> bool {
        self.bsdtar.is_some() || self.has_7z()
    }

    // A disk image the client lists but never extracts; the extract refusal names this.
    pub fn is_list_only(archive: &Path) -> bool {
        let name = archive.to_string_lossy().to_lowercase();
        LIST_ONLY_SUFFIXES.iter().any(|suffix| name.ends_with(*suffix))
    }

    // Extraction is chosen by what the archive is; a disk image builds no argv, so the client never starts a job for one.
    pub fn extract_argv(&self, archive: &Path, dest: &Path) -> Option<Vec<String>> {
        #[cfg(test)]
        if let Some(stub) = &self.stub {
            return Some(stub.extract.clone());
        }
        let name = archive.to_string_lossy().to_lowercase();
        if LIST_ONLY_SUFFIXES.iter().any(|suffix| name.ends_with(*suffix)) {
            return None;
        }
        match self.reader_for(archive)? {
            Reader::SevenZip => self.seven_extract(archive, dest),
            // bsdtar's secure-extraction default is exercised by the native archive tests.
            Reader::Bsdtar => Some(vec![
                self.bsdtar.clone()?,
                "-x".to_string(),
                "-f".to_string(),
                archive.exact_text().to_string(),
                "-C".to_string(),
                dest.exact_text().to_string(),
            ]),
        }
    }

    // Whether 7z can read this archive, which a zip stays readable by beside bsdtar and only 7z can unlock.
    pub fn seven_reads(&self, archive: &Path) -> bool {
        let zip = archive.to_string_lossy().to_lowercase().ends_with(ZIP_SUFFIX);
        self.has_7z() && (zip || self.reader_for(archive) == Some(Reader::SevenZip))
    }

    // 7z's own extract argv, which the test stub answers as it does for the plain one.
    pub(crate) fn seven_extract(&self, archive: &Path, dest: &Path) -> Option<Vec<String>> {
        #[cfg(test)]
        if let Some(stub) = &self.stub {
            return Some(stub.extract.clone());
        }
        Some(seven_extract_argv(self.seven_zip()?, archive, dest))
    }

    // `7z l -slt`, the technical listing whose keys are not localized; None unless 7z reads the archive.
    pub fn technical_list_argv(&self, archive: &Path) -> Option<Vec<String>> {
        #[cfg(test)]
        if let Some(stub) = &self.stub {
            stub.technical_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return Some(
                stub.first_technical
                    .lock()
                    .unwrap()
                    .take()
                    .unwrap_or_else(|| stub.technical.clone()),
            );
        }
        let program = self.seven_zip()?;
        self.seven_reads(archive).then(|| {
            vec![
                program.to_string(),
                "l".to_string(),
                "-slt".to_string(),
                archive.exact_text().to_string(),
            ]
        })
    }

    // The argv that lists an archive without extracting a byte of it.
    pub fn list_argv(&self, archive: &Path) -> Option<(Vec<String>, ListSpec)> {
        #[cfg(test)]
        if let Some(stub) = &self.stub {
            stub.indexed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        match self.reader_for(archive)? {
            Reader::SevenZip => Some((
                vec![
                    self.seven_zip()?.to_string(),
                    "l".to_string(),
                    "-ba".to_string(),
                    archive.exact_text().to_string(),
                ],
                seven_spec(),
            )),
            Reader::Bsdtar => Some((
                vec![
                    self.bsdtar.clone()?,
                    "-t".to_string(),
                    "-v".to_string(),
                    "-f".to_string(),
                    archive.exact_text().to_string(),
                ],
                tar_spec(),
            )),
        }
    }
}

// 7z's own extract, which asks its stdin for a password where the archive has one.
pub(crate) fn seven_extract_argv(program: &str, archive: &Path, dest: &Path) -> Vec<String> {
    vec![
        program.to_string(),
        "x".to_string(),
        "-bd".to_string(),
        "-y".to_string(),
        archive.exact_text().to_string(),
        format!("-o{}", dest.exact_text()),
    ]
}

#[cfg(test)]
#[path = "archive_tests.rs"]
mod tests;
