//! The native picture must reuse the window's faces without a process-wide SVG font scan, and its code must be read from disk before the first drag.
use super::{
    draw, raster, rehearsal_sketch, REHEARSED, REHEARSED_NAME, REHEARSED_PICTURES,
    REHEARSES_IN_TESTS, SETTLE,
};
use crate::g2::drag_drop::mounted_tests::{open, Root};
use crate::{g2::file_clipboard::carry, list::bench, list::Palette, row::marks::Mark};
use gpui::{ExternalDragImage, Window};
use std::{
    ffi::c_void,
    fs::File,
    io::Write,
    os::unix::io::AsRawFd,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

/// The `<text x>` raster draws the name at; the marks end left of it.
const NAME_LEFT: usize = 47;

/// Runs the named test of this module alone in a process of `binary` with `variable` set; its output once it passes.
fn alone(binary: &Path, name: &str, variable: &str, value: &str) -> String {
    let test = format!("{}::{name}", module_path!());
    let output = std::process::Command::new(binary)
        .args([
            "--exact",
            test.strip_prefix("flea_gui::").unwrap(),
            "--nocapture",
        ])
        .env(variable, value)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "fresh-process drag test failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Runs the named test of this module alone in a process of its own; true inside that process, which prints `done` when it passes.
fn fresh_process(name: &str, child: &str, done: &str) -> bool {
    if std::env::var_os(child).is_some() {
        return true;
    }
    let stdout = alone(&std::env::current_exe().unwrap(), name, child, "1");
    let line = stdout.lines().find(|line| line.contains(done));
    println!(
        "{}",
        line.expect("the fresh process must report that it passed")
    );
    false
}

/// Calls `raster` directly; a warm-up call with `run = false` runs prologue and epilogue to map this helper's own pages without calling `raster`.
#[inline(never)]
fn timed_raster(
    run: bool,
    flock: &carry::Flock,
    font: &gpui::Font,
    palette: Palette,
    window: &Window,
    app: &gpui::App,
) -> (Option<ExternalDragImage>, u64) {
    let before = major_faults();
    let picture = if run {
        raster(flock, font, palette, window, app)
    } else {
        None
    };
    let faults = major_faults() - before;
    (picture, faults)
}

/// This thread's major page faults so far, each one a read from disk it waited for: proc(5) stat, the tenth field after the name.
// Sample input: "4242 (flea_gui-0abde) R 4100 4242 4100 0 -1 4194560 3950 0 52 0 ..." gives 52.
fn major_faults() -> u64 {
    let stat = std::fs::read_to_string("/proc/thread-self/stat").unwrap();
    let fields = stat.rsplit_once(')').unwrap().1;
    fields.split_whitespace().nth(9).unwrap().parse().unwrap()
}

/// Pages the kernel has taken back from memory so far, whoever used them: proc(5) vmstat.
// Sample input: "pgsteal_anon 0" and "pgsteal_file 51200" on lines of their own give 51200.
fn pages_reclaimed() -> u64 {
    let stat = std::fs::read_to_string("/proc/vmstat").unwrap();
    let taken = ["pgsteal_anon ", "pgsteal_file "].map(|name| {
        let count = stat.lines().find_map(|line| line.strip_prefix(name));
        count.unwrap().parse::<u64>().unwrap()
    });
    taken.iter().sum()
}

unsafe extern "C" {
    fn posix_fadvise(fd: i32, offset: i64, len: i64, advice: i32) -> i32;
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
    fn mincore(addr: *mut c_void, len: usize, vec: *mut u8) -> i32;
    fn munmap(addr: *mut c_void, len: usize) -> i32;
    fn getpagesize() -> i32;
}

/// Drops the pages of `file` no process has mapped from the page cache, as a reboot leaves them.
fn drop_cached(file: &File) {
    // posix_fadvise(2) POSIX_FADV_DONTNEED; dirty pages stay, so a file just written is synced first.
    const POSIX_FADV_DONTNEED: i32 = 4;
    file.sync_all().unwrap();
    assert_eq!(
        unsafe { posix_fadvise(file.as_raw_fd(), 0, 0, POSIX_FADV_DONTNEED) },
        0
    );
}

/// Drops this test binary's pages no process has mapped from the page cache.
fn forget_own_code() {
    drop_cached(&File::open(std::env::current_exe().unwrap()).unwrap());
}

/// Why a cold drag cannot be measured here, if it cannot: most of `binary`'s pages stay in the page cache after they are dropped, as on tmpfs.
fn eviction_refused(binary: &Path) -> Option<String> {
    const PROT_READ: i32 = 1;
    const MAP_SHARED: i32 = 1;
    let file = File::open(binary).unwrap();
    drop_cached(&file);
    let len = usize::try_from(file.metadata().unwrap().len()).unwrap();
    let page = usize::try_from(unsafe { getpagesize() }).unwrap();
    let mut resident = vec![0u8; len.div_ceil(page)];
    // mincore(2) reads residency through a mapping whose pages are never touched, so the probe reads nothing back in.
    let at = unsafe {
        mmap(
            std::ptr::null_mut(),
            len,
            PROT_READ,
            MAP_SHARED,
            file.as_raw_fd(),
            0,
        )
    };
    assert_ne!(at as usize, usize::MAX, "mmap of the private copy failed");
    let asked = unsafe { mincore(at, len, resident.as_mut_ptr()) };
    assert_eq!(unsafe { munmap(at, len) }, 0);
    assert_eq!(asked, 0, "mincore of the private copy failed");
    let cached = resident.iter().filter(|page| **page & 1 == 1).count();
    (cached * 2 > resident.len()).then(|| format!(
        "{cached} of {} pages of a private copy of this test binary stayed in the page cache after posix_fadvise dropped them (a target directory on tmpfs keeps them), so a cold first drag cannot be told from a warm one here",
        resident.len()
    ))
}

/// A copy of this test binary in a marked `mktemp -d` root beside it: a file no other process has mapped, so every page of its drag code can be dropped.
struct PrivateCopy(PathBuf);

impl PrivateCopy {
    fn new() -> Self {
        let own = std::env::current_exe().unwrap();
        let beside = own.parent().unwrap();
        let made = std::process::Command::new("mktemp")
            .arg("-d")
            .arg(beside.join("flea-first-drag.XXXXXXXX"))
            .output()
            .expect("mktemp runs");
        assert!(made.status.success(), "mktemp -d failed");
        let root = PathBuf::from(String::from_utf8(made.stdout).unwrap().trim_end());
        assert!(root.is_absolute() && root.starts_with(beside) && root != beside);
        std::fs::write(root.join(".flea-test-root"), b"").unwrap();
        let copy = Self(root);
        // cp holds the write descriptor, so no child a sibling test forks inherits it and the exec cannot meet ETXTBSY.
        let copied = std::process::Command::new("cp")
            .arg(&own)
            .arg(copy.binary())
            .status()
            .expect("cp runs");
        assert!(copied.success(), "cp of the test binary failed");
        copy
    }

    fn binary(&self) -> PathBuf {
        self.0.join("flea_gui")
    }
}

impl Drop for PrivateCopy {
    fn drop(&mut self) {
        let beside = std::env::current_exe().unwrap();
        let owned = self.0.is_absolute()
            && beside
                .parent()
                .is_some_and(|beside| self.0.starts_with(beside) && self.0 != beside)
            && self.0.join(".flea-test-root").is_file();
        if owned {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// The count a child printed after `label`.
fn reported(output: &str, label: &str) -> u64 {
    let (_, count) = output
        .lines()
        .find_map(|line| line.split_once(label))
        .expect("the fresh process must report its count");
    println!("{label}{count}");
    count.trim().parse().unwrap()
}

const COLD: &str = "first_drag_reads_no_code_from_disk_on_the_ui_thread";
const COLD_CHILD: &str = "FLEA_FIRST_DRAG_COLD_TEST";
const UNREHEARSED: &str = "FIRST_DRAG_UNREHEARSED raster_major_faults=";
const REHEARSED_OK: &str = "FIRST_DRAG_COLD_OK rehearsal_major_faults=";
const REHEARSED_DRAG: &str = "FIRST_DRAG_REHEARSED raster_major_faults=";
/// Rehearsed processes to try while the kernel is reclaiming memory, which can drop a page between the rehearsal and the drag.
const ATTEMPTS: usize = 5;

/// One cold process: drops its own code, optionally lets the window rehearse as the product schedules it, then draws the first drag picture.
fn cold_drag(rehearsed: bool) {
    forget_own_code();
    let mut cx = bench::real_cx();
    let root = crate::g2::drag_drop::mounted_tests::Root::new("first-drag-cold");
    let (handle, _) = crate::g2::drag_drop::mounted_tests::open(&mut cx, root.src());
    let before = major_faults();
    if rehearsed {
        REHEARSES_IN_TESTS.store(true, Ordering::Relaxed);
        handle
            .update(&mut cx, |shell, window, cx| {
                shell.follow_file_drags(window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        assert!(
            !REHEARSED.load(Ordering::Relaxed),
            "a window that has not settled must not rehearse"
        );
        cx.executor().advance_clock(SETTLE);
        cx.run_until_parked();
        assert!(
            REHEARSED.load(Ordering::Relaxed),
            "a settled window must have rehearsed its drag picture"
        );
    }
    let rehearsal = major_faults() - before;
    let drawing = handle
        .update(&mut cx, |shell, window, cx| {
            let font = shell.active_typeface().font;
            let palette =
                Palette::inherited(&window.text_style(), crate::palette::Theme::default());
            let flock = carry::Flock {
                marks: vec![Mark::Image],
                name: "photo_2026-11-06_23-43-51.jpg".into(),
            };
            let app: &gpui::App = cx;
            let _ = timed_raster(false, &flock, &font, palette, window, app);
            let (picture, faults) = timed_raster(true, &flock, &font, palette, window, app);
            picture.unwrap();
            faults
        })
        .unwrap();
    if !rehearsed {
        println!("{UNREHEARSED}{drawing}");
        return;
    }
    println!("{REHEARSED_DRAG}{drawing}");
    println!("{REHEARSED_OK}{rehearsal}");
}

#[test]
fn first_drag_reads_no_code_from_disk_on_the_ui_thread() {
    if let Some(mode) = std::env::var_os(COLD_CHILD) {
        return cold_drag(mode == "rehearsed");
    }
    // Both children run a private copy: pages another process has mapped stay in the page cache, and every process of this binary maps them.
    let copy = PrivateCopy::new();
    // A builder that keeps the pages cannot measure this; it prints a SKIP line past the harness capture instead of passing silently.
    if let Some(reason) = eviction_refused(&copy.binary()) {
        let test = format!("{}::{COLD}", module_path!());
        let name = test.strip_prefix("flea_gui::").unwrap_or(&test);
        let _ = writeln!(std::io::stderr(), "SKIP {name}: {reason}");
        return;
    }
    let unrehearsed = reported(
        &alone(&copy.binary(), COLD, COLD_CHILD, "unrehearsed"),
        UNREHEARSED,
    );
    assert!(
        unrehearsed > 0,
        "an unrehearsed first drag read no code from disk although the private copy's pages left the page cache, so the test cannot tell a cold drag from a warm one"
    );
    let mut reads = Vec::new();
    let rehearsal = loop {
        let reclaimed = pages_reclaimed();
        let output = alone(&copy.binary(), COLD, COLD_CHILD, "rehearsed");
        reads.push(reported(&output, REHEARSED_DRAG));
        if reads.last() == Some(&0) {
            break reported(&output, REHEARSED_OK);
        }
        // Only a run the kernel took pages from is measured again; with none taken, the rehearsal missed the code itself.
        assert!(
            pages_reclaimed() > reclaimed && reads.len() < ATTEMPTS,
            "the first drag picture must not wait for code to be read from disk, reads in each rehearsed process: {reads:?}"
        );
    };
    assert!(
        rehearsal > 0,
        "the rehearsal read no code from disk, yet an unrehearsed drag waited for {unrehearsed} reads"
    );
}

#[test]
fn rehearsal_renders_all_printable_ascii_with_the_fixture_face() {
    const { assert!(REHEARSED_PICTURES >= 6) };
    for ch in ' '..='~' {
        assert!(REHEARSED_NAME.contains(ch), "rehearsal name omits {ch:?}");
    }
    let face = include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice();
    let mut cx = bench::real_cx();
    cx.update(|cx| {
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(face)])
    })
    .unwrap();
    let root = Root::new("first-drag-rehearsal");
    let (handle, _) = open(&mut cx, root.src());
    handle
        .update(&mut cx, |shell, window, cx| {
            let font = shell.active_typeface().font;
            let sketch = rehearsal_sketch(&font, window, cx).unwrap();
            assert!(sketch
                .fonts
                .iter()
                .any(|data| data.as_ref().as_ref() == face));
            let (_, text) = sketch.svg.split_once("<text ").unwrap();
            let (_, text) = text.split_once('>').unwrap();
            assert!(text.contains(" !&quot;#$%&amp;&apos;()*+,-./0123456789:;&lt;=&gt;?@"));
            let image = draw(&cx.svg_renderer(), &sketch).unwrap();
            let width = image.width() as usize;
            let left = NAME_LEFT * image.scale() as usize;
            let mut pixels = image.rgba().as_chunks::<4>().0.iter().enumerate();
            assert!(pixels.any(|(i, pixel)| i % width >= left && pixel[3] > 0));
        })
        .unwrap();
}

#[test]
fn first_drag_never_loads_the_svg_system_font_database() {
    if !fresh_process(
        "first_drag_never_loads_the_svg_system_font_database",
        "FLEA_FIRST_DRAG_FONT_TEST",
        "FIRST_DRAG_FONTS_OK",
    ) {
        return;
    }
    let mut cx = bench::real_cx();
    let root = crate::g2::drag_drop::mounted_tests::Root::new("first-drag-fonts");
    let (handle, _) = crate::g2::drag_drop::mounted_tests::open(&mut cx, root.src());
    handle
        .update(&mut cx, |shell, window, cx| {
            let font = shell.active_typeface().font;
            let palette =
                Palette::inherited(&window.text_style(), crate::palette::Theme::default());
            let renderer = cx.svg_renderer();
            assert_eq!(renderer.system_font_database_load_count(), 0);
            for name in ["alpha.txt", "日本語.txt", "مرحبا.txt", "café.txt"] {
                let flock = carry::Flock {
                    marks: vec![Mark::FileText],
                    name: name.into(),
                };
                for _ in 0..2 {
                    let image = raster(&flock, &font, palette, window, cx).unwrap();
                    let width = image.width() as usize;
                    let left = NAME_LEFT * window.scale_factor().ceil() as usize;
                    let mut pixels = image.rgba().as_chunks::<4>().0.iter().enumerate();
                    assert!(
                        pixels.any(|(i, p)| i % width >= left && p[3] > 0),
                        "{name} must draw name glyphs right of the marks"
                    );
                    assert_eq!(
                        renderer.system_font_database_load_count(),
                        0,
                        "drawing {name} must not scan system fonts, even on its first drag"
                    );
                }
            }
        })
        .unwrap();
    println!("FIRST_DRAG_FONTS_OK");
}
