//! Detached application launches can leave Flea's cgroup on systemd hosts.
use std::borrow::Cow;
use std::ffi::OsStr;
#[cfg(unix)]
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::process::Command;
#[cfg(unix)]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(unix)]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(unix)]
mod probe;

#[cfg(unix)]
unsafe extern "C" {
    fn geteuid() -> u32;
}

#[cfg(unix)]
const MAX_SLUG_LEN: usize = 48;
#[cfg(unix)]
static NEXT_SCOPE: AtomicU64 = AtomicU64::new(0);

#[cfg(unix)]
struct Config<'a> {
    opt_out: Option<&'a OsStr>,
    system: &'a Path,
    runtime_dir: Option<&'a OsStr>,
    path: Option<&'a OsStr>,
    euid: u32,
    probe_budget: std::time::Duration,
}

/// Prepare a user scope when available, otherwise keep the program's direct spawn semantics.
pub fn command(program: impl AsRef<OsStr>, label: &str) -> Command {
    command_with_args(program, label, std::iter::empty::<&OsStr>())
}

/// Keep arguments literal on systemd versions that expand dollar syntax in scopes.
pub fn command_with_args<I>(program: impl AsRef<OsStr>, label: &str, args: I) -> Command
where
    I: IntoIterator + Clone,
    I::Item: AsRef<OsStr>,
{
    command_with_args_in_path(program, label, args, std::env::var_os("PATH").as_deref())
}

/// Use the same search path as the caller's executable resolution.
pub fn command_with_args_in_path<I>(
    program: impl AsRef<OsStr>,
    label: &str,
    args: I,
    path: Option<&OsStr>,
) -> Command
where
    I: IntoIterator + Clone,
    I::Item: AsRef<OsStr>,
{
    Batch::default().command_with_args_in_path(program, label, args, path)
}

/// A failed manager probe is shared only by launches from the same operation.
#[derive(Default)]
pub struct Batch {
    #[cfg(unix)]
    manager_unavailable: bool,
}

impl Batch {
    pub fn command_with_args<I>(&mut self, program: impl AsRef<OsStr>, label: &str, args: I) -> Command
    where
        I: IntoIterator + Clone,
        I::Item: AsRef<OsStr>,
    {
        self.command_with_args_in_path(program, label, args, std::env::var_os("PATH").as_deref())
    }

    pub fn command_with_args_in_path<I>(
        &mut self,
        program: impl AsRef<OsStr>,
        label: &str,
        args: I,
        path: Option<&OsStr>,
    ) -> Command
    where
        I: IntoIterator + Clone,
        I::Item: AsRef<OsStr>,
    {
        #[cfg(unix)]
        {
            let opt_out = std::env::var_os("FLEA_NO_SYSTEMD_SCOPE");
            let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR");
            let config = Config {
                opt_out: opt_out.as_deref(),
                system: Path::new("/run/systemd/system"),
                runtime_dir: runtime_dir.as_deref(),
                path,
                // SAFETY: geteuid takes no arguments and cannot fail.
                euid: unsafe { geteuid() },
                probe_budget: probe::PROBE_BUDGET,
            };
            command_with_args_in(program.as_ref(), label, args, &config, self)
        }
        #[cfg(not(unix))]
        {
            let _ = (label, path);
            let mut child = Command::new(program.as_ref());
            child.args(args);
            child
        }
    }
}

#[cfg(unix)]
fn command_with_args_in<I>(
    program: &OsStr,
    label: &str,
    args: I,
    config: &Config<'_>,
    batch: &mut Batch,
) -> Command
where
    I: IntoIterator + Clone,
    I::Item: AsRef<OsStr>,
{
    let mut child = if args.clone().into_iter().any(|arg| has_dollar(arg.as_ref())) {
        Command::new(program)
    } else {
        command_in(program, label, config, batch)
    };
    child.args(args);
    crate::vulkan_env::restore(&mut child);
    child
}

pub fn label_from_path(path: &Path) -> Cow<'_, str> {
    path.file_name()
        .map_or(Cow::Borrowed("app"), OsStr::to_string_lossy)
}

#[cfg(unix)]
fn command_in(program: &OsStr, label: &str, config: &Config<'_>, batch: &mut Batch) -> Command {
    let Some(runner) = scope_runner(program, config, batch) else {
        return Command::new(program);
    };
    let mut child = Command::new(runner);
    child
        .args([
            "--user",
            "--scope",
            "--quiet",
            "--collect",
            "--slice=app.slice",
        ])
        .arg(format!("--unit={}", unit_name(label)))
        // Older systemd derives its default description from argv, which may contain non-UTF-8.
        .arg("--description=Flea app")
        .arg("--")
        .arg(program);
    child
}

#[cfg(unix)]
fn scope_runner(program: &OsStr, config: &Config<'_>, batch: &mut Batch) -> Option<PathBuf> {
    let path = config.path?;
    if config.opt_out.is_some_and(|value| {
        ["1", "true", "yes", "on"]
            .iter()
            .any(|truthy| value.eq_ignore_ascii_case(OsStr::new(truthy)))
    }) || has_dollar(program)
        || !config.system.is_dir()
    {
        return None;
    }
    let runtime_dir = Path::new(config.runtime_dir?);
    if !runtime_dir.is_absolute() {
        return None;
    }
    let runner = std::env::split_paths(path)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join("systemd-run"))
        .find(|candidate| crate::runtime_program::executable(candidate))?;
    if !can_launch(program, path) {
        return None;
    }
    let private_socket = runtime_dir.join("systemd/private");
    let socket = std::fs::symlink_metadata(&private_socket).ok()?;
    if !socket.file_type().is_socket() || socket.uid() != config.euid {
        return None;
    }
    if batch.manager_unavailable {
        return None;
    }
    batch.manager_unavailable = !probe::manager_is_live(&private_socket, config.euid, config.probe_budget);
    (!batch.manager_unavailable).then_some(runner)
}

#[cfg(unix)]
fn can_launch(program: &OsStr, path: &OsStr) -> bool {
    if program.as_encoded_bytes().contains(&b'/') {
        return crate::runtime_program::executable(Path::new(program));
    }
    // Direct spawn searches relative entries from the child's working directory.
    !program.is_empty()
        && std::env::split_paths(path)
            .take_while(|directory| directory.is_absolute())
            .any(|directory| crate::runtime_program::executable(&directory.join(program)))
}

#[cfg(unix)]
fn has_dollar(value: &OsStr) -> bool {
    value.as_encoded_bytes().contains(&b'$')
}

#[cfg(unix)]
fn unit_name(label: &str) -> String {
    let pid = std::process::id();
    let seq = NEXT_SCOPE.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    format!(
        "app-flea-{}-{pid:08x}{seq:016x}{nanos:016x}.scope",
        slug(label)
    )
}

#[cfg(unix)]
fn slug(label: &str) -> String {
    let label = label.strip_suffix(".desktop").unwrap_or(label);
    let mut slug = String::new();
    for ch in label.chars() {
        if slug.len() == MAX_SLUG_LEN {
            break;
        }
        match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' => slug.push(ch.to_ascii_lowercase()),
            '.' if !slug.is_empty() => slug.push('.'),
            '.' => {}
            _ if !slug.is_empty() && !slug.ends_with('-') => slug.push('-'),
            _ => {}
        }
    }
    let trimmed = slug.trim_end_matches(['-', '.']);
    if trimmed.is_empty() {
        "app".into()
    } else {
        trimmed.into()
    }
}

#[cfg(all(test, unix))]
#[path = "app_scope_tests.rs"]
mod tests;
