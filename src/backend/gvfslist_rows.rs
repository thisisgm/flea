use super::super::listing::{GioMeta, GioTarget, Listing};
use super::super::{iomount, mountinfo, scan::dot_hidden};
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Instant;

// Fallback modes for a gio that omits unix::mode, matching what the SMB FUSE stat reports.
const MODE_FILE: u32 = 0o100700;
const MODE_DIR: u32 = 0o40700;
const MODE_LINK: u32 = 0o120777;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowKind {
    Regular,
    Directory,
    Symlink,
    Shortcut,
    Other,
}

pub(crate) struct RawGvfsRow {
    pub name: Vec<u8>,
    pub kind: RowKind,
    pub size: u64,
    pub mtime: i64,
    pub mode: u32,
    pub unix_mode: Option<u32>,
    pub target: String,
}

pub struct GvfsRow {
    pub name: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub(super) kind: RowKind,
    rule_hidden: bool,
    pub size: u64,
    pub mtime: i64,
    pub target: String,
    // Decimal st_mode as gio reported it, None when the backend omitted the key.
    pub unix_mode: Option<u32>,
}

pub(super) fn mode_for(kind: RowKind) -> u32 {
    match kind {
        RowKind::Directory => MODE_DIR,
        // GVFS FUSE reports G_FILE_TYPE_SHORTCUT (e.g. Google Docs) as S_IFLNK, never S_IFREG.
        RowKind::Symlink | RowKind::Shortcut => MODE_LINK,
        RowKind::Regular => MODE_FILE,
        // Unknown or special rows with no unix::mode carry no type bits so callers fall back to lstat.
        RowKind::Other => 0,
    }
}

// Sample input: "sp%20ace.txt" answers b"sp ace.txt"; "%FF" preserves the raw byte.
fn percent_decode(segment: &str) -> Vec<u8> {
    let bytes = segment.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

// Sample input: "tab\\x5ctname" answers "tab\\tname"; a plain "sp ace" passes through.
fn unescape_target(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() && bytes[i + 1] == b'x' {
            let hi = (bytes[i + 2] as char).to_digit(16);
            let lo = (bytes[i + 3] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h * 16 + l) as u8);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// Sample input: "smb://192.168.21.25/isos/flea-b036-nas-1790537810/fix-10k/file-00001.txt\t10\t(regular)\ttime::modified=1790537811"
pub fn parse_line(line: &str, hidden: bool) -> Result<Option<GvfsRow>, String> {
    parse_row(line, hidden, None)
}

pub(crate) fn parse_raw_line(line: &str) -> Result<RawGvfsRow, String> {
    let mut parts = line.splitn(4, '\t');
    let uri = parts
        .next()
        .ok_or_else(|| "gio line has no uri".to_string())?;
    let size_str = parts
        .next()
        .ok_or_else(|| format!("gio line has no size: {}", line))?;
    let type_str = parts
        .next()
        .ok_or_else(|| format!("gio line has no type: {}", line))?;
    // WebDAV and similar backends omit the fourth field when no requested attributes are set.
    let attrs = parts.next().unwrap_or("");
    // The URI is encoded, so a tab or newline in a name cannot split this line; decode only the last segment.
    let slash = uri
        .rfind('/')
        .ok_or_else(|| format!("gio uri has no slash: {}", uri))?;
    let segment = &uri[slash + 1..];
    if segment.is_empty() {
        return Err(format!("gio uri names nothing: {}", uri));
    }
    let name = percent_decode(segment);
    let size: u64 = size_str
        .parse()
        .map_err(|_| format!("gio size is not a number: {}", size_str))?;
    let kind = match type_str {
        "(directory)" => RowKind::Directory,
        "(symlink)" => RowKind::Symlink,
        "(regular)" => RowKind::Regular,
        "(shortcut)" => RowKind::Shortcut,
        "(special)" | "(mountable)" | "(unknown)" => RowKind::Other,
        _ => return Err(format!("gio type is not known: {}", type_str)),
    };
    let is_symlink = kind == RowKind::Symlink;
    // gio prints standard::* before time::* before unix::*, so the real keys follow the target.
    let mut target = String::new();
    let keys = match (is_symlink, attrs.find("standard::symlink-target=")) {
        (true, Some(at)) => {
            let rest = &attrs[at + "standard::symlink-target=".len()..];
            match rest
                .rfind(" time::modified=")
                .or_else(|| rest.rfind(" unix::mode="))
            {
                Some(rel) => {
                    target = unescape_target(&rest[..rel]);
                    &rest[rel + 1..]
                }
                None => {
                    target = unescape_target(rest);
                    ""
                }
            }
        }
        _ => attrs,
    };
    let mtime_key = "time::modified=";
    // GIO stores time::modified as an unsigned 64-bit value (pre-1970 wraps past i64::MAX); missing dates default to 0.
    let mtime: i64 = match keys.find(mtime_key) {
        Some(mtime_at) => {
            let mtime_rest = &keys[mtime_at + mtime_key.len()..];
            let mtime_end = mtime_rest.find(' ').unwrap_or(mtime_rest.len());
            let raw = &mtime_rest[..mtime_end];
            if let Ok(unsigned) = raw.parse::<u64>() {
                unsigned as i64
            } else {
                raw.parse::<i64>()
                    .map_err(|_| format!("gio mtime is not a number: {}", mtime_rest))?
            }
        }
        None => 0,
    };
    // corner: only a parsed decimal unix::mode replaces the fallback; absent or garbled keeps it.
    let mode_key = "unix::mode=";
    let unix_mode = keys.find(mode_key).and_then(|at| {
        let rest = &keys[at + mode_key.len()..];
        rest[..rest.find(' ').unwrap_or(rest.len())]
            .parse::<u32>()
            .ok()
    });
    let mode = unix_mode.unwrap_or_else(|| mode_for(kind));
    Ok(RawGvfsRow { name, kind, size, mtime, mode, unix_mode, target })
}

fn parse_row(
    line: &str,
    hidden: bool,
    hidden_names: Option<&HashSet<Vec<u8>>>,
) -> Result<Option<GvfsRow>, String> {
    let raw = parse_raw_line(line)?;
    let rule_hidden = hidden_names.is_some_and(|names| names.contains(&raw.name));
    if !hidden && (raw.name.starts_with(b".") || rule_hidden) {
        return Ok(None);
    }
    Ok(Some(GvfsRow {
        name: String::from_utf8_lossy(&raw.name).into_owned(),
        is_dir: raw.kind == RowKind::Directory,
        is_symlink: raw.kind == RowKind::Symlink,
        kind: raw.kind,
        rule_hidden,
        size: raw.size,
        mtime: raw.mtime,
        target: raw.target,
        unix_mode: raw.unix_mode,
    }))
}

// Sample input: "smb://h/share/%2Ehidden\t16\t(regular)\ttime::modified=1".
fn is_rule_row(line: &str) -> bool {
    let mut fields = line.splitn(4, '\t');
    let Some((_, segment)) = fields.next().and_then(|uri| uri.rsplit_once('/')) else {
        return false;
    };
    (segment == dot_hidden::NAME
        || (segment.starts_with(['.', '%'])
            && percent_decode(segment) == dot_hidden::NAME.as_bytes()))
        && fields.nth(1) == Some("(regular)")
}

fn read_rules(path: &Path, deadline: Instant) -> Option<HashSet<Vec<u8>>> {
    if Instant::now() >= deadline {
        return None;
    }
    read_rules_with_body(path, &mountinfo::read_body(), deadline)
}

pub(crate) fn read_rules_with_body(
    path: &Path,
    body: &str,
    deadline: Instant,
) -> Option<HashSet<Vec<u8>>> {
    let remaining = deadline.checked_duration_since(Instant::now())?;
    let dir = path.to_path_buf();
    iomount::call_with(
        path,
        body,
        "scan",
        remaining.min(iomount::CALL_DEADLINE),
        iomount::STUCK_TTL,
        move || dot_hidden::read(&dir),
    )
    .ok()
    .flatten()
}

#[cfg(test)]
pub(crate) fn build_listing(text: &str, hidden: bool, path: &str) -> Result<Listing, String> {
    build_listing_before(text, hidden, path, Instant::now() + super::GIO_TIMEOUT)
}

// Sample input: "smb://h/share/a.txt\t3\t(regular)\ttime::modified=100\n"
pub(crate) fn build_listing_before(
    text: &str,
    hidden: bool,
    path: &str,
    deadline: Instant,
) -> Result<Listing, String> {
    let path = flea::bytename::text_path(path);
    let gvfs = super::is_gvfs(&path);
    let base = std::fs::metadata(&path).ok();
    // Load rules before inserting rows so the filter can match the raw names.
    let hidden_names = if text.lines().any(is_rule_row) {
        read_rules(&path, deadline)
    } else {
        None
    };
    let mut l = Listing::new();
    if let Some(meta) = base {
        l.base_dev = meta.dev();
        l.base_ino = Some(meta.ino());
        if gvfs {
            l.base_writable = Some(
                if super::super::gvfsroot::gvfs_modes_are_real(&path) == Some(false) {
                    // Synthetic-mode GVFS backends (SMB, WebDAV, Drive) map access::can-write to S_IWUSR.
                    meta.mode() & 0o200 != 0
                } else {
                    // Real-mode backends (NFS, SFTP, FTP) report remote owner bits in st_mode; ask access(2) once.
                    query_dir_writable(&path)
                },
            );
        }
    } else if gvfs {
        l.base_writable = Some(false);
    }
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let Some(row) = parse_row(line, hidden, hidden_names.as_ref())? else {
            continue;
        };
        // A reported unix::mode is the backend's own stat; without it the SMB constants stay.
        let mode = row.unix_mode.unwrap_or_else(|| mode_for(row.kind));
        let Some(index) = l.push_entry(&row.name, row.is_dir, row.is_symlink) else {
            continue;
        };
        if row.rule_hidden {
            l.spans[index].mark_hidden();
        }
        let name_off = l.spans[index].off;
        l.gio_meta.push(GioMeta {
            name_off,
            mode,
            size: row.size,
            mtime: row.mtime,
        });
        if row.is_symlink && !row.target.is_empty() {
            l.gio_targets.push(GioTarget {
                name_off,
                target: row.target,
            });
        }
    }
    l.gio_meta.shrink_to_fit();
    l.gio_targets.shrink_to_fit();
    Ok(l)
}

#[cfg(test)]
type WritableHook = Box<dyn FnMut(&Path) -> bool>;

#[cfg(test)]
thread_local! {
    static TEST_DIR_WRITABLE: std::cell::RefCell<Option<WritableHook>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn with_test_dir_writable<R>(
    hook: impl FnMut(&Path) -> bool + 'static,
    f: impl FnOnce() -> R,
) -> R {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            TEST_DIR_WRITABLE.with(|slot| *slot.borrow_mut() = None);
        }
    }
    TEST_DIR_WRITABLE.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
    let _guard = Guard;
    f()
}

fn query_dir_writable(path: &Path) -> bool {
    #[cfg(test)]
    if let Some(answer) = TEST_DIR_WRITABLE.with(|slot| slot.borrow_mut().as_mut().map(|f| f(path))) {
        return answer;
    }
    super::super::ops::dir_writable(path)
}
