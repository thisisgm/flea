// Readahead that needs no recorded list: the window's binary, its libraries, the Vulkan driver and the caches it reads.
use super::{advise_range, open_regular};
use std::fs;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

// Startup runs from the front of the text, which tools/flea-startup-order lays out, so only that part is queued.
const MAX_TEXT_BYTES: u64 = 10 * 1024 * 1024;
const MAX_DATA_BYTES: u64 = 16 * 1024 * 1024;
const MAX_LIB_BYTES: u64 = 32 * 1024 * 1024;
const MAX_CACHE_BYTES: u64 = 16 * 1024 * 1024;
// fontconfig keeps one small file per font directory.
const MAX_FONT_CACHE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_CACHE_FILES: usize = 64;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;

const ELF_HEADER_BYTES: usize = 64;
const ELF_PROGRAM_BYTES: usize = 56;
const MAX_PROGRAMS: usize = 64;
const PT_LOAD: u32 = 1;
const PF_X: u32 = 1;
// PF_R, PF_W and PF_X: a segment with none of them is never touched.
const PF_ANY: u32 = 7;

const LIB_DIRS: [&str; 4] = [
    "/usr/lib64",
    "/usr/lib",
    "/usr/lib/x86_64-linux-gnu",
    "/usr/lib/aarch64-linux-gnu",
];
const CORE_LIBS: [&str; 8] = [
    "libvulkan.so.1",
    "libwayland-client.so.0",
    "libxkbcommon.so.0",
    "libfontconfig.so.1",
    "libfreetype.so.6",
    "libdrm.so.2",
    "libexpat.so.1",
    "libzstd.so.1",
];
const ICD_DIRS: [&str; 2] = ["/etc/vulkan/icd.d", "/usr/share/vulkan/icd.d"];
// The operator named the drivers with one of these, so which manifest the loader reads is not ours to guess.
const DRIVER_CHOICES: [&str; 3] = [
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_LOADER_DRIVERS_SELECT",
];

/// The launcher's side, before exec: the recorded list, or the binary it will exec and its libraries when there is none.
pub fn warm_launch(list: Option<&Path>, binary: &Path) {
    match list {
        Some(list) => super::do_warm(list),
        None => advise_binary(binary),
    }
    advise_caches();
}

/// The window's own side, before Vulkan starts. exec ended the launcher's thread wherever it was, and only now
/// is the driver filter the launcher chose in the environment.
pub fn warm_window(list: Option<&Path>) {
    match (list, std::env::current_exe()) {
        (Some(list), _) => super::do_warm(list),
        (None, Ok(binary)) => advise_binary(&binary),
        (None, Err(_)) => {}
    }
    let chosen = DRIVER_CHOICES
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    if !chosen {
        let disabled = std::env::var(crate::vulkan_env::DISABLE).unwrap_or_default();
        for library in driver_libraries(&ICD_DIRS.map(PathBuf::from), &disabled) {
            advise_file(&library, MAX_LIB_BYTES);
        }
    }
    advise_caches();
}

fn advise_binary(binary: &Path) {
    if let Some(file) = binary.to_str().and_then(open_regular) {
        for segment in load_segments(&file) {
            let cap = if segment.text {
                MAX_TEXT_BYTES
            } else {
                MAX_DATA_BYTES
            };
            advise_range(&file, segment.offset, segment.length.min(cap));
        }
    }
    for library in CORE_LIBS.iter().filter_map(|name| find_library(name)) {
        advise_file(&library, MAX_LIB_BYTES);
    }
}

// Both are read rather than mapped, so a recorded list of mapped pages never holds them.
fn advise_caches() {
    let home = crate::userfile::env_dir("HOME").map(|home| home.join(".cache"));
    let cache = crate::userfile::env_dir("XDG_CACHE_HOME").or(home);
    if let Some(cache) = &cache {
        for file in files_named(&cache.join("gpui-wgpu"), pipeline_cache) {
            advise_file(&file, MAX_CACHE_BYTES);
        }
    }
    let user = cache.map(|cache| cache.join("fontconfig"));
    for dir in [Some(PathBuf::from("/var/cache/fontconfig")), user]
        .into_iter()
        .flatten()
    {
        for file in files_named(&dir, |name| name.contains(".cache-")) {
            advise_file(&file, MAX_FONT_CACHE_BYTES);
        }
    }
}

// Sample input: pipeline-v1-8086-7d55.bin. A later format is read the same way, so its number is not fixed here.
fn pipeline_cache(name: &str) -> bool {
    name.starts_with("pipeline-v") && name.ends_with(".bin")
}

fn files_named(dir: &Path, wanted: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_str().is_some_and(&wanted))
        .take(MAX_CACHE_FILES)
        .map(|entry| entry.path())
        .collect()
}

fn advise_file(path: &Path, cap: u64) {
    let resolved = fs::canonicalize(path).ok();
    let Some(file) = resolved
        .as_deref()
        .and_then(Path::to_str)
        .and_then(open_regular)
    else {
        return;
    };
    if let Ok(meta) = file.metadata() {
        advise_range(&file, 0, meta.len().min(cap));
    }
}

fn find_library(name: &str) -> Option<PathBuf> {
    LIB_DIRS
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.is_file())
}

/// The library of every installed driver the loader will not skip. `disabled` is the launcher's filter, whole manifest
/// names split by commas; a glob in it is an operator's, and which drivers that leaves is not guessed.
fn driver_libraries(dirs: &[PathBuf], disabled: &str) -> Vec<PathBuf> {
    if disabled.contains(['*', '~']) {
        return Vec::new();
    }
    let skipped = |name: &str| {
        disabled
            .split(',')
            .any(|one| one.trim().eq_ignore_ascii_case(name))
    };
    dirs.iter()
        .flat_map(|dir| files_named(dir, |name| name.ends_with(".json") && !skipped(name)))
        .filter_map(|manifest| {
            crate::backend::regfile::read_text(&manifest, MAX_MANIFEST_BYTES).ok()
        })
        .filter_map(|text| driver_library(&text))
        .collect()
}

// Sample input: {"ICD":{"library_path":"/usr/lib/libvulkan_intel.so"}}; a bare file name is found where the linker would.
fn driver_library(manifest: &str) -> Option<PathBuf> {
    let doc = crate::jsondoc::parse(manifest).ok()?;
    let library = doc.get("ICD")?.get("library_path")?.as_str()?.to_owned();
    if library.starts_with('/') {
        return Some(PathBuf::from(library));
    }
    (!library.contains('/'))
        .then(|| find_library(&library))
        .flatten()
}

#[derive(Debug, PartialEq)]
struct Segment {
    offset: u64,
    length: u64,
    text: bool,
}

// Every PT_LOAD segment of a little-endian ELF64 file: read-only data and relocations, text, and writable data.
fn load_segments(file: &fs::File) -> Vec<Segment> {
    let mut header = [0u8; ELF_HEADER_BYTES];
    if file.read_exact_at(&mut header, 0).is_err() || !header.starts_with(b"\x7fELF\x02\x01") {
        return Vec::new();
    }
    let size = usize::from(u16::from_le_bytes([header[54], header[55]]));
    let count = usize::from(u16::from_le_bytes([header[56], header[57]]));
    if size < ELF_PROGRAM_BYTES || count > MAX_PROGRAMS {
        return Vec::new();
    }
    let mut table = vec![0u8; size * count];
    if file.read_exact_at(&mut table, long(&header, 32)).is_err() {
        return Vec::new();
    }
    table
        .chunks_exact(size)
        .filter_map(|entry| {
            let flags = word(entry, 4);
            let segment = Segment {
                offset: long(entry, 8),
                length: long(entry, 32),
                text: flags & PF_X != 0,
            };
            (word(entry, 0) == PT_LOAD && flags & PF_ANY != 0 && segment.length > 0)
                .then_some(segment)
        })
        .collect()
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(std::array::from_fn(|i| bytes[at + i]))
}

fn long(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(std::array::from_fn(|i| bytes[at + i]))
}

#[cfg(test)]
#[path = "prefetch_cold_tests.rs"]
mod tests;
