// The image probe behind flashimage: kind from the name confirmed by magic, sizes in the sandbox.
use crate::backend::flash::IMAGE_SUFFIXES;
use flea::bytename::ExactText as _;
use std::path::Path;
use std::time::Duration;

// The probe's own deadline, short: xz --list on a local file answers in milliseconds.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
// Hard wall-clock ceiling for a remote probe so a slow-drip share cannot hold the worker open.
const REMOTE_PROBE_TIMEOUT: Duration = Duration::from_secs(15);
// 1 MiB of listing output, far past any header this probe reads.
const CAPTURE_CAP: usize = 1024 * 1024;
// ISO 9660's signature and where it sits.
const ISO_OFFSET: usize = 32769;
const ISO_MAGIC: &[u8] = b"CD001";
// Enough head to hold every magic below plus the ISO offset.
const HEAD_BYTES: usize = 32774;
// One read off a tool's stdout pipe.
const READ_BYTES: usize = 8192;
// How often a wait on the tool looks at the clock again.
const POLL_STEP: Duration = Duration::from_millis(20);

pub struct Probe {
    pub kind: String,
    pub bytes: u64,
    pub unpacked: u64,
    pub known: bool,
    pub member: String,
}

enum HeadCheck {
    Refused(u64),
    Matched(u64),
}

// Sample name: "raspios-arm64.img.xz" answers xz when its head holds the xz magic too.
pub fn probe(path: &Path) -> Probe {
    let refused = |bytes| Probe { kind: String::new(), bytes, unpacked: 0, known: false, member: String::new() };
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_lowercase();
    let named = kind_of_name(&name).to_string();
    let table = crate::backend::iomount::mount_table()
        .unwrap_or_else(|_| crate::backend::mountinfo::MountTable::empty());
    let owned = path.to_path_buf();
    let check_kind = named.clone();
    // Remote stat and head reads stay behind iomount so a dead server cannot wedge the worker.
    let Ok(checked) = crate::backend::iomount::call_in(path, &table, "flashimage", move || {
        let bytes = owned.metadata().map(|m| m.len()).unwrap_or(0);
        if check_kind.is_empty() {
            return HeadCheck::Refused(bytes);
        }
        let Some((mut file, head)) = read_head(&owned) else {
            return HeadCheck::Refused(bytes);
        };
        if !magic_holds(&check_kind, &head) {
            return HeadCheck::Refused(bytes);
        }
        if check_kind == "zip" && zip_fast_refuse(&mut file) {
            return HeadCheck::Refused(bytes);
        }
        HeadCheck::Matched(bytes)
    }) else {
        return refused(0);
    };
    let HeadCheck::Matched(bytes) = checked else {
        let HeadCheck::Refused(bytes) = checked else { unreachable!() };
        return refused(bytes);
    };
    match named.as_str() {
        "iso" | "img" => Probe { kind: named, bytes, unpacked: bytes, known: true, member: String::new() },
        "gz" | "bz2" => Probe { kind: named, bytes, unpacked: 0, known: false, member: String::new() },
        "xz" => {
            let (unpacked, known) = xz_size(path, &table);
            Probe { kind: named, bytes, unpacked, known, member: String::new() }
        }
        "zst" => {
            let owned = path.to_path_buf();
            let (unpacked, known) = crate::backend::iomount::call_in(path, &table, "flashimage", move || {
                crate::backend::flashzstd::unpacked_size(&owned)
            }).unwrap_or((0, false));
            Probe { kind: named, bytes, unpacked, known, member: String::new() }
        }
        "zip" => zip_probe(path, bytes, &table),
        _ => refused(bytes),
    }
}

// The suffix alone, before magic confirms it; a name and magic that disagree refuse the row.
pub(crate) fn kind_of_name(name: &str) -> &str {
    IMAGE_SUFFIXES.iter().find(|(suffix, _)| name.ends_with(suffix)).map_or("", |(_, kind)| kind)
}

// True when the head holds CD001 at ISO 9660's own offset; both the .iso file and a zipped member ask this.
fn iso_signature(head: &[u8]) -> bool {
    head.get(ISO_OFFSET..ISO_OFFSET + ISO_MAGIC.len()) == Some(ISO_MAGIC)
}

// Sample head: FD 37 7A 58 5A 00 answers xz; PK 03 04 answers zip.
pub(crate) fn magic_holds(kind: &str, head: &[u8]) -> bool {
    match kind {
        "iso" => iso_signature(head),
        "img" => true,
        "xz" => head.starts_with(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00]),
        "gz" => head.starts_with(&[0x1F, 0x8B]),
        "zst" => head.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]),
        "bz2" => head.starts_with(b"BZh"),
        "zip" => head.starts_with(&[0x50, 0x4B, 0x03, 0x04]),
        _ => false,
    }
}

// None for anything but a regular file: a fifo's open never returns and would hold the loop.
fn read_head(path: &Path) -> Option<(std::fs::File, Vec<u8>)> {
    use std::io::Read;
    let mut buf = vec![0u8; HEAD_BYTES];
    let mut file = crate::backend::regfile::open_regular(path)?;
    let mut got = 0;
    while got < HEAD_BYTES {
        match file.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(_) => break,
        }
    }
    buf.truncate(got);
    Some((file.into_inner(), buf))
}

// Fast refusal from the central directory when a zip clearly cannot hold one image; any doubt falls through to bsdtar.
fn zip_fast_refuse(file: &mut std::fs::File) -> bool {
    let Ok(mut input) = crate::backend::imgthumb::container::Input::new(file) else {
        return false;
    };
    let cap = crate::backend::archivelist::ARCHIVE_NAME_CAP as u64;
    let Some(read) = crate::backend::imgthumb::zip_directory::Directory::read_bounded(&mut input, cap) else {
        return false;
    };
    let Ok(dir) = read else {
        return true;
    };
    let mut files = dir.entries.iter().filter(|e| !e.is_dir());
    let Some(only) = files.next() else {
        return true;
    };
    if files.next().is_some() {
        return true;
    }
    let lower = String::from_utf8_lossy(&only.name).to_lowercase();
    !(lower.ends_with(".iso") || lower.ends_with(".img") || lower.ends_with(".raw"))
}

// Sample robot line: "file\t1\t1\t100072\t100000\t..." answers 100000.
fn parse_xz_robot(text: &str) -> Option<u64> {
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.first() == Some(&"file") && fields.len() > 4
            && let Ok(n) = fields[4].trim().parse::<u64>() {
                return Some(n);
            }
    }
    None
}

fn wrap_probe(inner: &[String], path: &Path) -> Vec<String> {
    let mut full = crate::backend::sandbox::wrap_readonly(inner, path);
    crate::backend::sandbox::add_status(&mut full, inner.len());
    full
}

fn xz_list_argv(path: &Path) -> Vec<String> {
    vec!["xz".into(), "--robot".into(), "--list".into(), "--".into(), path.exact_text().into()]
}

fn xz_size(path: &Path, table: &crate::backend::mountinfo::MountTable) -> (u64, bool) {
    let inner = xz_list_argv(path);
    match capture_for(&wrap_probe(&inner, path), path, table) {
        Some(text) => parse_xz_robot(&text).map_or((0, false), |n| (n, true)),
        None => (0, false),
    }
}

// The one file member beside any folders when it alone is an image, else nothing.
pub(crate) fn zip_image_member(names: &[crate::backend::archivelist::Entry]) -> String {
    let mut files = names.iter().filter(|e| !e.is_dir);
    let Some(only) = files.next() else { return String::new(); };
    if files.next().is_some() {
        return String::new();
    }
    let lower = only.name.to_lowercase();
    if lower.ends_with(".iso") || lower.ends_with(".img") || lower.ends_with(".raw") { only.name.clone() } else { String::new() }
}

// The name list is capped while the count is exact, so a listing that names fewer rows than it counted could hide a second file past the cap; only a whole listing names one member.
pub(crate) fn zip_member(contents: &crate::backend::archivelist::Contents) -> String {
    if contents.entries != contents.names.len() {
        return String::new();
    }
    zip_image_member(&contents.names)
}

// A zip qualifies only with exactly one file member, and that member an image by the same rules.
fn zip_probe(path: &Path, bytes: u64, table: &crate::backend::mountinfo::MountTable) -> Probe {
    let refused = Probe {
        kind: String::new(),
        bytes,
        unpacked: 0,
        known: false,
        member: String::new(),
    };
    let Some(bsdtar) = crate::backend::sandbox::programs::bsdtar() else {
        return refused;
    };
    let inner = vec![
        bsdtar.exact_text().into_owned(),
        "-tvf".to_string(),
        path.exact_text().to_string(),
    ];
    let Some(text) = capture_for(&wrap_probe(&inner, path), path, table) else {
        return refused;
    };
    let contents = crate::backend::archivelist::parse_reader(
        std::io::BufReader::new(text.as_bytes()),
        &crate::backend::archivespec::tar_spec(),
    );
    if contents.failed {
        return refused;
    }
    let member = zip_member(&contents);
    if member.is_empty() {
        return refused;
    }
    if member.to_lowercase().ends_with(".iso") && !zip_member_is_iso(path, &member, table) {
        return refused;
    }
    Probe { kind: "zip".to_string(), bytes, unpacked: contents.unpacked, known: true, member }
}

fn zip_member_argv(bsdtar: &Path, path: &Path, member: &str) -> Vec<String> {
    vec![
        bsdtar.exact_text().into_owned(),
        "-xOf".to_string(),
        path.exact_text().to_string(),
        "--".to_string(),
        crate::backend::flashpipe::escape_member(member),
    ]
}

// An .iso member earns its kind only when its head holds CD001, read through the member pipe.
fn zip_member_is_iso(path: &Path, member: &str, table: &crate::backend::mountinfo::MountTable) -> bool {
    let Some(bsdtar) = crate::backend::sandbox::programs::bsdtar() else { return false };
    let inner = zip_member_argv(&bsdtar, path, member);
    let Some(head) = capture_head_for(&wrap_probe(&inner, path), HEAD_BYTES, path, table) else { return false };
    iso_signature(&head)
}

#[cfg(test)]
thread_local! {
    static SANDBOX_SPAWNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn capture(argv: &[String]) -> Option<String> {
    let table = crate::backend::mountinfo::MountTable::empty();
    capture_for(argv, Path::new("/"), &table)
}

fn capture_for(argv: &[String], path: &Path, table: &crate::backend::mountinfo::MountTable) -> Option<String> {
    spawn_capture(argv, CAPTURE_CAP, false, path, table).and_then(|bytes| String::from_utf8(bytes).ok())
}

fn capture_head_for(
    argv: &[String],
    cap: usize,
    path: &Path,
    table: &crate::backend::mountinfo::MountTable,
) -> Option<Vec<u8>> {
    spawn_capture(argv, cap, true, path, table)
}

fn spawn_capture(
    argv: &[String],
    cap: usize,
    head_only: bool,
    path: &Path,
    table: &crate::backend::mountinfo::MountTable,
) -> Option<Vec<u8>> {
    if !crate::backend::sandbox::available() {
        return None;
    }
    let (mount, remote) = table.classify_io(path);
    if remote && crate::backend::iomount::is_stuck(&mount, crate::backend::iomount::STUCK_TTL) {
        return None;
    }
    #[cfg(test)]
    SANDBOX_SPAWNS.with(|count| count.set(count.get() + 1));
    let jailed = crate::backend::jail::spawn_jailed(argv, |cmd| {
        cmd.stdin(std::process::Stdio::null());
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::null());
    }).ok()?;
    let (silence, total_limit) = if remote {
        (crate::backend::iomount::CALL_DEADLINE, REMOTE_PROBE_TIMEOUT)
    } else {
        (PROBE_TIMEOUT, PROBE_TIMEOUT)
    };
    // A silent tool may still be reading a healthy server, so it never marks the mount stuck.
    collect_with_silence(jailed, cap, head_only, silence, total_limit).ok().flatten()
}

#[cfg(test)]
fn collect(jailed: crate::backend::jail::Jailed, cap: usize, head_only: bool, silence: Duration) -> Option<Vec<u8>> {
    collect_with_silence(jailed, cap, head_only, silence, silence).ok().flatten()
}

// Reads stdout up to cap, enforcing both per-chunk silence and a hard total wall-clock ceiling.
fn collect_with_silence(
    mut jailed: crate::backend::jail::Jailed,
    cap: usize,
    head_only: bool,
    silence: Duration,
    total_limit: Duration,
) -> Result<Option<Vec<u8>>, ()> {
    let mut reader = jailed.child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        if let Some(pipe) = reader.as_mut() {
            use std::io::Read;
            let mut sent = 0usize;
            let mut chunk = [0u8; READ_BYTES];
            while sent < cap {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        sent += n;
                        if tx.send(chunk[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    });
    let hard_deadline = std::time::Instant::now() + total_limit;
    let mut out = Vec::new();
    loop {
        let remaining = hard_deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            crate::backend::jail::kill_tree(&mut jailed);
            return Err(());
        }
        match rx.recv_timeout(silence.min(remaining)) {
            Ok(chunk) => {
                out.extend_from_slice(&chunk);
                if out.len() >= cap {
                    crate::backend::jail::kill_tree(&mut jailed);
                    return Ok(head_only.then_some(out));
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let exit_deadline = (std::time::Instant::now() + silence).min(hard_deadline);
                return exited_cleanly(&mut jailed, exit_deadline).map(|ok| ok.then_some(out));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Do not join the reader thread: a D-state child on a dead FUSE mount holds stdout open.
                crate::backend::jail::kill_tree(&mut jailed);
                return Err(());
            }
        }
    }
}

// Ok(true) on zero exit before the silence deadline, Ok(false) on non-zero exit, Err(()) on timeout.
fn exited_cleanly(jailed: &mut crate::backend::jail::Jailed, deadline: std::time::Instant) -> Result<bool, ()> {
    loop {
        match jailed.child.try_wait() {
            Ok(Some(status)) => return Ok(status.success()),
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(POLL_STEP),
            Ok(None) => {
                crate::backend::jail::kill_tree(jailed);
                return Err(());
            }
            Err(_) => {
                crate::backend::jail::kill_tree(jailed);
                return Ok(false);
            }
        }
    }
}

#[cfg(test)]
#[path = "flashimage_tests.rs"]
mod tests;
