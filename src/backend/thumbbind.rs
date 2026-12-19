use crate::backend::manifestdir::current_uid;
use crate::backend::sandbox;
use flea::bytename::ExactText as _;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

// A program under a read-only system mount or a jail symlink is already in reach.
const JAIL_ROOTS: [&str; 8] = [
    "/usr",
    "/etc",
    "/bin",
    "/sbin",
    "/lib",
    "/lib64",
    "/nix/store",
    "/run/current-system",
];
const MOUNTED: [&str; 4] = ["/usr", "/etc", "/nix/store", "/run/current-system"];
// The jail mounts these itself, and a bind must never shadow them.
const KERNEL: [&str; 3] = ["/proc", "/dev", "/sys"];
const ANY_EXECUTE_BIT: u32 = 0o111;
const GROUP_OR_OTHER_WRITE: u32 = 0o022;
// The kernel gives up on a chain of links at 40.
const MAX_HOPS: usize = 40;

// The decoder's jail for one job plus the read-only bind that puts its program in reach; None refuses the job. See AGENTS.md "Thumbnail sandbox".
pub fn wrap(inner: &[String], input: &Path, output: &Path) -> Option<Vec<String>> {
    wrap_with(inner, input, output, sandbox::wrap)
}

pub(super) fn wrap_with(
    inner: &[String],
    input: &Path,
    output: &Path,
    jail: impl FnOnce(&[String], &Path, &Path) -> Vec<String>,
) -> Option<Vec<String>> {
    let binds = program_binds(Path::new(inner.first()?), input, output)?;
    let mut argv = jail(inner, input, output);
    let at = argv.len() - inner.len();
    argv.splice(at..at, binds);
    sandbox::add_status(&mut argv, inner.len());
    Some(argv)
}

// Sample answers: "/usr/bin/convert" gives no argument, "/home/u/.local/bin/t" gives "--ro-bind <target> /home/u/.local/bin/t".
fn program_binds(program: &Path, input: &Path, output: &Path) -> Option<Vec<String>> {
    if !program.is_absolute() || program.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    let target = std::fs::canonicalize(program).ok()?;
    let hops = hops(program);
    let args = rows(program, &target, &hops);
    if args.is_empty() {
        return Some(args);
    }
    let clear = |p: &Path| !within(p, &KERNEL) && p != input && p != output;
    let meta = std::fs::metadata(&target).ok()?;
    (trusted(&meta, current_uid())
        && clear(program)
        && clear(&target)
        && hops.iter().all(|h| clear(h)))
    .then_some(args)
}

// The paths a link chain names after the program, each as the jail would look it up: a link's text taken against its own directory.
fn hops(program: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut here = program.to_path_buf();
    while found.len() < MAX_HOPS {
        let Ok(text) = std::fs::read_link(&here) else {
            break;
        };
        let Some(base) = here.parent().and_then(|p| std::fs::canonicalize(p).ok()) else {
            break;
        };
        here = fold(&base.join(text));
        found.push(here.clone());
    }
    found
}

// A path with its dot components folded away by name alone.
fn fold(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

// The bind arguments by path alone: a program the jail reaches binds nothing, a link out of /usr binds its target at every hop of its chain and at itself, and any other path gets the target under the program's own name.
fn rows(program: &Path, target: &Path, hops: &[PathBuf]) -> Vec<String> {
    if !within(program, &JAIL_ROOTS) {
        return bind(target, program);
    }
    let mut at: Vec<&Path> = Vec::new();
    for hop in hops.iter().filter(|h| !within(h, &JAIL_ROOTS)) {
        if !at.contains(&hop.as_path()) {
            at.push(hop);
        }
    }
    if !within(target, &MOUNTED) && !at.contains(&target) {
        at.push(target);
    }
    at.into_iter().flat_map(|to| bind(target, to)).collect()
}

fn bind(target: &Path, at: &Path) -> Vec<String> {
    vec![
        "--ro-bind".to_string(),
        target.exact_text().to_string(),
        at.exact_text().to_string(),
    ]
}

// A regular executable that only root or this user can have written, so the bind hands the jail nothing a stranger shaped.
fn trusted(meta: &std::fs::Metadata, me: u32) -> bool {
    let mode = meta.mode();
    meta.is_file()
        && mode & ANY_EXECUTE_BIT != 0
        && mode & GROUP_OR_OTHER_WRITE == 0
        && (meta.uid() == 0 || meta.uid() == me)
}

fn within(path: &Path, roots: &[&str]) -> bool {
    roots.iter().any(|r| path.starts_with(r))
}

#[cfg(test)]
#[path = "thumbbind_tests.rs"]
mod tests;
