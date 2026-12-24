// What a launch reads ahead: the recorded list, or without one the window's binary, its libraries and the driver, then the files it only opens.
use super::elf::{Image, Kind};
use super::jobs::{advise_ends, advise_file, advise_parts, claim_file, Queue};
use super::{advise_range, list};
use std::fs;
use std::path::{Path, PathBuf};

// How much of one binary a launch needs, by kind; what is left out faults in as it always did.
struct Share {
    text: u64,
    read_only_head: u64,
    read_only_tail: u64,
}
const MAX_DATA_BYTES: u64 = 16 * 1024 * 1024;
// Startup runs from the front of the text, which tools/flea-startup-order lays out, and the unwind tables behind the read-only data are not read.
const WINDOW_SHARE: Share = Share {
    text: 9 * 1024 * 1024,
    read_only_head: 6 * 1024 * 1024,
    read_only_tail: 0,
};
// A driver's code is used all over, but startup faults only the front of text and the tail of read-only tables.
const DRIVER_SHARE: Share = Share {
    text: 5 * 1024 * 1024,
    read_only_head: 64 * 1024,
    read_only_tail: 1024 * 1024,
};
// Startup touches under 2 MiB of any linked library (libc ~1.7 MiB, libstdc++ ~1.5 MiB); reading past that saturates cold I/O.
const MAX_LIB_BYTES: u64 = 2 * 1024 * 1024;
const MAX_CACHE_BYTES: u64 = 16 * 1024 * 1024;
// fontconfig keeps one small file per font directory.
const MAX_FONT_CACHE_BYTES: u64 = 2 * 1024 * 1024;
// The configuration files and manifests a launch parses are a few KB each.
const MAX_CONFIG_BYTES: u64 = 256 * 1024;
const MAX_DIR_FILES: usize = 128;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const FONT_HEAD_BYTES: u64 = 256 * 1024;
const FONT_TAIL_BYTES: u64 = 512 * 1024;
const ARCHIVE_HEAD_BYTES: u64 = 512 * 1024;

const LIB_DIRS: [&str; 4] = [
    "/usr/lib64",
    "/usr/lib",
    "/usr/lib/x86_64-linux-gnu",
    "/usr/lib/aarch64-linux-gnu",
];
// Opened by name at run time, so the binary's own link table does not list them.
const OPENED_LIBS: [&str; 2] = ["libvulkan.so.1", "libwayland-client.so.0"];
const ICD_DIRS: [&str; 2] = ["/etc/vulkan/icd.d", "/usr/share/vulkan/icd.d"];
const LAYER_DIRS: [&str; 4] = [
    "/etc/vulkan/implicit_layer.d",
    "/usr/share/vulkan/implicit_layer.d",
    "/etc/vulkan/explicit_layer.d",
    "/usr/share/vulkan/explicit_layer.d",
];
// Fontconfig reads only active symlinks under conf.d (resolved by claim_file), never unenabled files in conf.avail.
const CONFIG_DIRS: [&str; 2] = ["/etc/fonts/conf.d", "/usr/share/drirc.d"];
const CONFIG_FILES: [&str; 3] = [
    "/etc/fonts/fonts.conf",
    "/etc/fonts/local.conf",
    "/etc/drirc",
];
const LINK_CACHE: &str = "/etc/ld.so.cache";
const LOCALE_ARCHIVE: &str = "/usr/lib/locale/locale-archive";
// Omarchy's default interface font; the first recorded list names whichever font this user has instead.
const FONT_DIR: &str = "/usr/share/fonts/TTF";
const FONT_FACES: [&str; 4] = ["Regular", "Bold", "Italic", "BoldItalic"];
// The operator named the drivers with one of these, so which manifest the loader reads is not ours to guess.
const DRIVER_CHOICES: [&str; 3] = [
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_LOADER_DRIVERS_SELECT",
];

/// Reads everything a launch of `binary` needs and returns when it is queued. `filter` answers with the drivers the
/// loader will skip, or None when that is not known, and is asked only when no recorded list names the driver.
pub(super) fn warm(
    list: Option<&Path>,
    binary: &Path,
    filter: impl FnOnce() -> Option<String> + Send + 'static,
) {
    let queue = Queue::default();
    let recorded = list.is_some_and(|path| list::queue(&queue, path, binary));
    if !recorded {
        queue_binary(&queue, binary);
        queue.first(move |queue| queue_driver(queue, filter));
        for name in OPENED_LIBS {
            queue.first(move |queue| queue_library(queue, name));
        }
        queue_unlinked(&queue);
    }
    queue_read_files(&queue, &Home::from_env(), !recorded);
    queue.run();
}

/// The page-cache half of `flea --launch-warm`: a recorded list and nothing else.
pub fn do_warm(list: &Path) {
    let queue = Queue::default();
    super::list::queue_any(&queue, list);
    queue.run();
}

/// The window's own side, when no launcher left a helper: the driver filter is in its environment by now.
pub fn warm_window(list: Option<&Path>) {
    let Ok(binary) = std::env::current_exe() else {
        return;
    };
    warm(list, &binary, || {
        Some(std::env::var(crate::vulkan_env::DISABLE).unwrap_or_default())
    });
}

/// Reads libraries a process is about to open by name, and everything they link, and returns when they are queued.
pub fn warm_libraries(names: &[&str]) {
    let queue = Queue::default();
    for name in names {
        let name = name.to_string();
        queue.first(move |queue| queue_library(queue, &name));
    }
    queue.run();
}

pub(super) fn queue_binary(queue: &Queue, binary: &Path) {
    let binary = binary.to_path_buf();
    queue.first(move |queue| {
        queue_image(queue, &binary, &WINDOW_SHARE);
    });
}

fn queue_driver(queue: &Queue, filter: impl FnOnce() -> Option<String>) {
    let chosen = DRIVER_CHOICES
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    let Some(disabled) = (!chosen).then(filter).flatten() else {
        return;
    };
    for library in driver_libraries(&ICD_DIRS.map(PathBuf::from), &disabled) {
        queue_image(queue, &library, &DRIVER_SHARE);
    }
}

// Writable data holds the relocations the linker applies before anything runs, so it goes ahead of the code.
fn queue_image(queue: &Queue, path: &Path, share: &Share) {
    let Some(file) = claim_file(queue, path) else {
        return;
    };
    let Some((needed, mut segments)) =
        Image::read(&file).map(|image| (image.needed(), image.segments()))
    else {
        return;
    };
    for name in needed {
        queue.first(move |queue| queue_library(queue, &name));
    }
    segments.sort_by_key(|segment| match segment.kind {
        Kind::Writable => 0,
        Kind::Text => 1,
        Kind::ReadOnly => 2,
    });
    let parts = segments
        .iter()
        .flat_map(|segment| parts_of(segment.kind, segment.offset, segment.length, share))
        .collect();
    advise_parts(queue, file, parts);
}

// Offset and length of what is read of one segment: its first bytes, then its last ones where the share asks for them.
fn parts_of(kind: Kind, offset: u64, length: u64, share: &Share) -> Vec<(u64, u64)> {
    let (head, tail) = match kind {
        Kind::Writable => (MAX_DATA_BYTES, 0),
        Kind::Text => (share.text, 0),
        Kind::ReadOnly => (share.read_only_head, share.read_only_tail),
    };
    let head = length.min(head);
    let tail = (length - head).min(tail);
    let end = offset.saturating_add(length - tail);
    [(offset, head), (end, tail)]
        .into_iter()
        .filter(|(_, length)| *length > 0)
        .collect()
}

// A linked library is read whole, and the libraries it is linked with follow it.
fn queue_library(queue: &Queue, name: &str) {
    let Some(file) = find_library(name).and_then(|path| claim_file(queue, &path)) else {
        return;
    };
    if let Ok(meta) = file.metadata() {
        advise_range(&file, 0, queue.grant(meta.len().min(MAX_LIB_BYTES)));
    }
    for name in Image::read(&file).map_or_else(Vec::new, |image| image.needed()) {
        queue.first(move |queue| queue_library(queue, &name));
    }
}

// Mapped files no link table names, which a recorded list holds from the second launch on.
fn queue_unlinked(queue: &Queue) {
    queue.first(|queue| advise_file(queue, Path::new(LINK_CACHE), MAX_LIB_BYTES));
    queue.later(|queue| advise_ends(queue, Path::new(LOCALE_ARCHIVE), ARCHIVE_HEAD_BYTES, 0));
    for face in FONT_FACES {
        let font = Path::new(FONT_DIR).join(format!("JetBrainsMonoNerdFont-{face}.ttf"));
        queue.later(move |queue| advise_ends(queue, &font, FONT_HEAD_BYTES, FONT_TAIL_BYTES));
    }
}

// The user's own folders, so a test can name them.
struct Home {
    cache: Option<PathBuf>,
    config: Option<PathBuf>,
    data: Option<PathBuf>,
}

impl Home {
    fn from_env() -> Self {
        let home = crate::userfile::env_dir("HOME");
        let dir = |name: &str, under: &str| {
            crate::userfile::env_dir(name).or_else(|| Some(home.as_ref()?.join(under)))
        };
        Self {
            cache: dir("XDG_CACHE_HOME", ".cache"),
            config: dir("XDG_CONFIG_HOME", ".config"),
            data: dir("XDG_DATA_HOME", ".local/share"),
        }
    }
}

// Read rather than mapped, so a recorded list of mapped pages never holds them.
// Fontconfig .cache-* files are mmap'd and already captured in a recorded list, so skip scanning them when recorded.
fn queue_read_files(queue: &Queue, home: &Home, include_font_caches: bool) {
    if let Some(cache) = &home.cache {
        queue_dir(
            queue,
            cache.join("gpui-wgpu"),
            MAX_CACHE_BYTES,
            pipeline_cache,
        );
        let index = super::shaders::dir(cache).join("index");
        queue.later(move |queue| advise_file(queue, &index, MAX_CACHE_BYTES));
        if include_font_caches {
            queue_dir(
                queue,
                cache.join("fontconfig"),
                MAX_FONT_CACHE_BYTES,
                font_cache,
            );
        }
    }
    if include_font_caches {
        let system = PathBuf::from("/var/cache/fontconfig");
        queue_dir(queue, system, MAX_FONT_CACHE_BYTES, font_cache);
    }
    for file in CONFIG_FILES {
        queue.later(move |queue| advise_file(queue, Path::new(file), MAX_CONFIG_BYTES));
    }
    if let Some(config) = &home.config {
        let file = config.join("fontconfig/fonts.conf");
        queue.later(move |queue| advise_file(queue, &file, MAX_CONFIG_BYTES));
        queue_dir(
            queue,
            config.join("fontconfig/conf.d"),
            MAX_CONFIG_BYTES,
            any_file,
        );
    }
    for dir in CONFIG_DIRS {
        queue_dir(queue, dir.into(), MAX_CONFIG_BYTES, any_file);
    }
    let vulkan = home.data.iter().map(|data| data.join("vulkan"));
    let own = vulkan.flat_map(|dir| ["icd.d", "implicit_layer.d"].map(|name| dir.join(name)));
    let shared = ICD_DIRS.iter().chain(&LAYER_DIRS).map(PathBuf::from);
    for dir in own.chain(shared) {
        queue_dir(queue, dir, MAX_MANIFEST_BYTES, manifest);
    }
}

fn queue_dir(queue: &Queue, dir: PathBuf, cap: u64, wanted: fn(&fs::DirEntry, &str) -> bool) {
    queue.later(move |queue| {
        for file in files_named(&dir, wanted) {
            queue.later(move |queue| advise_file(queue, &file, cap));
        }
    });
}

// Sample input: pipeline-v1-8086-7d55.bin. A later format is read the same way, so its number is not fixed here.
fn pipeline_cache(_: &fs::DirEntry, name: &str) -> bool {
    name.starts_with("pipeline-v") && name.ends_with(".bin")
}

// fontconfig links each older format's name to the one real file, and those links would fill the limit first.
fn font_cache(entry: &fs::DirEntry, name: &str) -> bool {
    name.contains(".cache-") && entry.file_type().is_ok_and(|kind| kind.is_file())
}

fn any_file(_: &fs::DirEntry, _: &str) -> bool {
    true
}

fn manifest(_: &fs::DirEntry, name: &str) -> bool {
    name.ends_with(".json")
}

fn files_named(dir: &Path, wanted: impl Fn(&fs::DirEntry, &str) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| wanted(entry, name))
        })
        .take(MAX_DIR_FILES)
        .map(|entry| entry.path())
        .collect()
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
        .flat_map(|dir| files_named(dir, |entry, name| manifest(entry, name) && !skipped(name)))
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

#[cfg(test)]
#[path = "prefetch_cold_tests.rs"]
mod tests;
