// Compress member lists live in a read-only file inside the jail so selections past bwrap's 9,000-arg cap and ARG_MAX work.
use crate::backend::archive::{Formats, STORE_LINKS, ZIP_TYPE};
use crate::backend::archiveops::zipplan;
use crate::backend::archivepass::{HEADER_ENCRYPTION, PASSWORD_PROMPT, ZIP_AES};
use crate::backend::archivework::{run_boxed_cancellable_extra, Work};
use crate::backend::opsreq::op_err;
use crate::error::{from_io, FleaError};
use flea::bytename::ExactText as _;
use std::fs::OpenOptions;
use std::io::{BufWriter, ErrorKind, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

// Mounted at root so it never collides with user files under /tmp or parent and stays pure ASCII for 7z.
pub(crate) const JAIL_LIST_PATH: &str = "/.flea-names";
const HOST_LIST_NAME: &str = ".flea-names";
const SEVEN_UTF8_LIST: &str = "-scsUTF-8";
const NO_TOOL: &str = "no installed tool can create that format";
const MAX_THREADS: usize = 8;
// xz multithreading takes ~120 MiB per thread (~150 MiB worst-case); half of available/jail memory keeps headroom.
const XZ_BYTES_PER_THREAD: u64 = 120 * 1024 * 1024;

pub(crate) struct Prepared {
    pub inner: Vec<String>,
    pub jail_extra: Vec<String>,
}

pub(crate) struct Target<'a> {
    pub format: &'a str,
    pub staged: &'a Path,
    pub parent: &'a Path,
    pub names: &'a [String],
    pub skipped: &'a [String],
}

// 7z reads -scsUTF-8 list files line by line, so names with line breaks or invalid UTF-8 stay on argv after --.
pub(crate) fn seven_list_safe(name: &str) -> bool {
    let raw = flea::bytename::text_name(name);
    let bytes = raw.as_bytes();
    std::str::from_utf8(bytes).is_ok() && !bytes.iter().any(|&b| matches!(b, b'\n' | b'\r' | b'\0'))
}

pub(crate) fn prepare_plain(
    formats: &Formats,
    target: &Target<'_>,
    work: &Work,
) -> Result<Prepared, FleaError> {
    #[cfg(test)]
    let use_seam = formats.has_compress_seam();
    #[cfg(not(test))]
    let use_seam = false;
    if use_seam || target.names.is_empty() {
        let mut inner = formats
            .compress_argv(target.format, target.staged, target.parent, target.names)
            .ok_or_else(|| op_err("archive", target.format, NO_TOOL))?;
        if formats.seven_writes(target.format) {
            zipplan::exclude(&mut inner, target.skipped);
        }
        return Ok(Prepared {
            inner,
            jail_extra: Vec::new(),
        });
    }
    if !formats.offers(target.format) {
        return Err(op_err("archive", target.format, NO_TOOL));
    }
    if formats.seven_writes(target.format) {
        let program = formats
            .seven_zip()
            .ok_or_else(|| op_err("archive", target.format, NO_TOOL))?;
        return prepare_seven(program, target, None, work);
    }
    let program = formats
        .bsdtar()
        .ok_or_else(|| op_err("archive", target.format, NO_TOOL))?;
    prepare_bsdtar(program, target, work)
}

pub(crate) fn prepare_password(
    program: &str,
    target: &Target<'_>,
    encrypt_names: bool,
    work: &Work,
) -> Result<Prepared, FleaError> {
    if target.names.is_empty() {
        let mut inner = crate::backend::archivepass::compress_argv(
            program,
            target.format,
            target.staged,
            target.parent,
            target.names,
            encrypt_names,
        );
        zipplan::exclude(&mut inner, target.skipped);
        return Ok(Prepared {
            inner,
            jail_extra: Vec::new(),
        });
    }
    prepare_seven(program, target, Some(encrypt_names), work)
}

pub(crate) fn run_plain(formats: &Formats, target: &Target<'_>, work: &mut Work, cancel: &AtomicBool) -> Result<(), FleaError> {
    let prep = prepare_plain(formats, target, work)?;
    run_with_option_fallback(formats.bsdtar(), prep, target, work, cancel)
}

// Retry once without --options when an older bsdtar refuses the threads option before writing anything.
pub(crate) fn run_with_option_fallback(
    bsdtar: Option<&str>, prep: Prepared, target: &Target<'_>, work: &mut Work, cancel: &AtomicBool,
) -> Result<(), FleaError> {
    let had_opt = prep.inner.get(3).map(String::as_str) == Some("--options");
    let res = run_boxed_cancellable_extra("archive", prep.inner, &prep.jail_extra, target.parent, work, cancel);
    if let Err(err) = res {
        let refusal = err.msg.contains("Undefined option:")
            || err.msg.contains("Unknown module name:")
            || err.msg.contains("Invalid or unsupported options");
        let empty = match target.staged.symlink_metadata() {
            Err(e) => e.kind() == ErrorKind::NotFound,
            Ok(m) if m.is_file() && m.len() == 0 => std::fs::remove_file(target.staged).is_ok(),
            Ok(_) => false,
        };
        if had_opt && !cancel.load(Ordering::Relaxed) && refusal && empty && let Some(program) = bsdtar {
            let fallback = bsdtar_argv(program, target, None);
            return run_boxed_cancellable_extra("archive", fallback, &prep.jail_extra, target.parent, work, cancel);
        }
        return Err(err);
    }
    Ok(())
}

pub(crate) fn thread_option_for(format: &str, cores: usize, avail_mem: Option<u64>) -> Option<String> {
    let filter = match format { "tar.zst" => "zstd", "tar.xz" => "xz", _ => return None };
    let mut threads = cores.clamp(1, MAX_THREADS);
    if format == "tar.xz" {
        let cap = crate::backend::sandbox::ADDRESS_SPACE_BYTES;
        let budget = avail_mem.map_or(cap, |m| m.min(cap)) / 2;
        threads = threads.min((budget / XZ_BYTES_PER_THREAD).max(1) as usize);
    }
    (threads > 1).then(|| format!("{filter}:threads={threads}"))
}

pub(crate) fn parse_mem_available(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find_map(|line| line.strip_prefix("MemAvailable:"))?;
    line.split_whitespace().next()?.parse::<u64>().ok()?.checked_mul(1024)
}

fn bsdtar_thread_option(format: &str) -> Option<String> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let mem = std::fs::read_to_string("/proc/meminfo").ok().and_then(|text| parse_mem_available(&text));
    thread_option_for(format, cores, mem)
}

fn bsdtar_argv(program: &str, target: &Target<'_>, option: Option<String>) -> Vec<String> {
    let staged = target.staged.exact_text();
    let parent = target.parent.exact_text();
    let mut inner: Vec<String> = [program, "-a", "-c", "-f", &staged, "-C", &parent, "-s", ",^\\./,,S", "--null", "-T", JAIL_LIST_PATH]
        .into_iter().map(String::from).collect();
    if let Some(opt) = option { inner.splice(3..3, ["--options".into(), opt]); }
    inner
}

// bsdtar --null -T reads every legal Linux filename verbatim; ./ with -s strips the prefix without activating @ archive copy.
pub(crate) fn prepare_bsdtar(program: &str, target: &Target<'_>, work: &Work) -> Result<Prepared, FleaError> {
    let host_list = write_list_file(work, |writer| {
        for name in target.names {
            let raw = flea::bytename::text_name(name);
            writer.write_all(b"./")?;
            writer.write_all(raw.as_bytes())?;
            writer.write_all(b"\0")?;
        }
        Ok(())
    })?;
    Ok(Prepared { inner: bsdtar_argv(program, target, bsdtar_thread_option(target.format)), jail_extra: jail_extra(Some(&host_list), None) })
}

// 7z strips outer quotes per line and keeps inner quotes and spaces; "./name" also defeats BOM, -switch and @list prefixes.
fn prepare_seven(
    program: &str,
    target: &Target<'_>,
    password: Option<bool>,
    work: &Work,
) -> Result<Prepared, FleaError> {
    let (mut listed, mut odd) = (Vec::new(), Vec::new());
    for name in target.names {
        if seven_list_safe(name) {
            listed.push(name.as_str());
        } else {
            odd.push(name.as_str());
        }
    }
    if listed.is_empty() {
        let mut inner = seven_head(program, target.format, password, false);
        inner.push(target.staged.exact_text().to_string());
        inner.extend(odd.iter().map(|n| {
            target
                .parent
                .join(&*flea::bytename::text_name(n))
                .exact_text()
                .to_string()
        }));
        zipplan::exclude(&mut inner, target.skipped);
        return Ok(Prepared {
            inner,
            jail_extra: Vec::new(),
        });
    }
    let host_list = write_list_file(work, |writer| {
        for name in &listed {
            writer.write_all(b"\"./")?;
            writer.write_all(name.as_bytes())?;
            writer.write_all(b"\"\n")?;
        }
        Ok(())
    })?;
    let mut inner = seven_head(program, target.format, password, true);
    inner.push(target.staged.exact_text().to_string());
    // Exclusions stay before -- so 7z reads every -x! as a switch even when odd names follow --.
    zipplan::exclude(&mut inner, target.skipped);
    inner.push(format!("@{JAIL_LIST_PATH}"));
    if !odd.is_empty() {
        inner.push("--".to_string());
        inner.extend(odd.iter().map(|n| format!("./{n}")));
    }
    Ok(Prepared {
        inner,
        jail_extra: jail_extra(Some(&host_list), Some(target.parent)),
    })
}

fn seven_head(program: &str, format: &str, password: Option<bool>, with_list: bool) -> Vec<String> {
    let mut argv = vec![program.to_string(), "a".to_string()];
    if password.is_some() {
        argv.push(PASSWORD_PROMPT.to_string());
    }
    argv.extend([
        "-bd".to_string(),
        "-spd".to_string(),
        STORE_LINKS.to_string(),
    ]);
    if format == "zip" {
        argv.push(ZIP_TYPE.to_string());
        if password.is_some() {
            argv.push(ZIP_AES.to_string());
        }
    } else if password == Some(true) {
        argv.push(HEADER_ENCRYPTION.to_string());
    }
    if with_list {
        argv.push(SEVEN_UTF8_LIST.to_string());
    }
    argv
}

fn write_list_file(
    work: &Work,
    fill: impl FnOnce(&mut BufWriter<std::fs::File>) -> std::io::Result<()>,
) -> Result<PathBuf, FleaError> {
    let path = work.dir.join(HOST_LIST_NAME);
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|e| from_io("archive", &path.exact_text(), &e))?;
    let mut writer = BufWriter::new(file);
    fill(&mut writer)
        .and_then(|()| writer.flush())
        .map_err(|e| from_io("archive", &path.exact_text(), &e))?;
    Ok(path)
}

// Binding host_list read-only over itself keeps it immutable inside the writable work directory too.
fn jail_extra(list_file: Option<&Path>, chdir: Option<&Path>) -> Vec<String> {
    let mut extra = Vec::new();
    if let Some(host) = list_file {
        let host_text = host.exact_text().to_string();
        extra.extend([
            "--ro-bind".to_string(),
            host_text.clone(),
            host_text.clone(),
            "--ro-bind".to_string(),
            host_text,
            JAIL_LIST_PATH.to_string(),
        ]);
    }
    if let Some(dir) = chdir {
        extra.extend(["--chdir".to_string(), dir.exact_text().to_string()]);
    }
    extra
}
