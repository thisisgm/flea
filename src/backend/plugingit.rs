// Git for plugins added from a URL: clone, fetch, validate and fast-forward.
use super::pluginfs::{self, finish};
use super::regfile;
use crate::oflags::O_NOFOLLOW;
use flea::bytename::ExactText as _;
use flea::ui_logic_plugin_settings::manifest::{self, Manifest};
use std::fs;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};
use std::process::{Command, Stdio};
use std::time::Duration;

// Git's own network work, not a plugin's start, so it gets a longer deadline.
pub const GIT_DEADLINE: Duration = Duration::from_secs(120);
// Allow room for loose Git objects and refs as well as the shallow clone's packed metadata.
const MAX_METADATA_ENTRIES: usize = 16_384;
const MAX_METADATA_DEPTH: usize = 32;

// Git with no system or user config, no hooks and no fsmonitor, so no repository setting runs code of its own.
fn command() -> Command {
    let mut command = Command::new("git");
    command.args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "protocol.ext.allow=never",
        ])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_CONFIG_COUNT")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

pub(super) fn git(args: &[&str], deadline: Duration) -> Result<(), String> {
    let child = command().args(args).spawn().map_err(|e| e.to_string())?;
    finish(child, deadline)
}

pub fn clone(url: &str, to: &Path, deadline: Duration) -> Result<(), String> {
    git(
        &[
            "clone",
            "--depth",
            "1",
            "--quiet",
            "--",
            url,
            &to.exact_text(),
        ],
        deadline,
    )
}

// The settings a clone writes; anything else in a plugin's .git/config could run code or move the work tree.
fn allowed(key: &str) -> bool {
    const PLAIN: [&str; 9] = [
        "core.repositoryformatversion",
        "core.filemode",
        "core.bare",
        "core.logallrefupdates",
        "core.ignorecase",
        "core.precomposeunicode",
        "core.symlinks",
        "remote.origin.url",
        "remote.origin.fetch",
    ];
    PLAIN.contains(&key)
        || (key.starts_with("branch.") && (key.ends_with(".remote") || key.ends_with(".merge")))
}

// A real .git folder inside the plugin, sharing no other repository's config, holding only what a clone writes.
fn plain_repo(folder: &Path) -> Result<(), String> {
    let dir = folder.join(".git");
    let real = fs::symlink_metadata(&dir)
        .map(|m| m.is_dir())
        .unwrap_or(false);
    if !fs::symlink_metadata(folder).is_ok_and(|meta| meta.is_dir())
        || !real
        || fs::symlink_metadata(dir.join("commondir")).is_ok()
    {
        return Err(format!("{} is not a plain repository", folder.display()));
    }
    let config = dir.join("config");
    read_config(folder).ok_or_else(|| format!("{} cannot be read", config.display()))?;
    let mut child = Command::new("git")
        .args(["config", "--no-includes", "--null", "--list", "--file"])
        .arg(&config)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdout = child.stdout.take().ok_or("no output")?;
    // Read on its own thread so the deadline below holds even if the config was swapped for a fifo.
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        stdout.read_to_end(&mut out).map(|_| out)
    });
    let ran = finish(child, CONFIG_DEADLINE);
    let output = reader
        .join()
        .map_err(|_| "no output".to_string())?
        .map_err(|e| e.to_string())?;
    ran.map_err(|e| format!("{}: {e}", config.display()))?;
    // Sample output: "core.bare\nfalse\0remote.origin.url\nfile:///src\0".
    for pair in output.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let key = String::from_utf8_lossy(pair.split(|b| *b == b'\n').next().unwrap_or_default())
            .to_lowercase();
        if !allowed(&key) {
            return Err(format!("{} sets {key}", config.display()));
        }
    }
    // This checkout is updated in place, so Git metadata must stay within it.
    let mut pending = vec![(dir, 0)];
    let mut entries = 0;
    while let Some((path, depth)) = pending.pop() {
        for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            entries += 1;
            if entries > MAX_METADATA_ENTRIES {
                return Err(format!("plugin Git metadata exceeds the {MAX_METADATA_ENTRIES}-entry limit"));
            }
            let depth = depth + 1;
            if depth > MAX_METADATA_DEPTH {
                return Err(format!("plugin Git metadata exceeds the depth limit of {MAX_METADATA_DEPTH}"));
            }
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                pending.push((entry.path(), depth));
            } else if !kind.is_file() {
                return Err("plugin Git metadata contains a link or special file".into());
            }
        }
    }
    Ok(())
}

struct Repo<'a> {
    folder: &'a Path,
    deadline: Duration,
}

impl Repo<'_> {
    fn command(&self) -> Command {
        let mut command = command();
        command.current_dir(self.folder).args(["--git-dir=.git", "--work-tree=."]);
        command
    }

    fn run(&self, args: &[&str]) -> Result<(), String> {
        let child = self.command().args(args).spawn().map_err(|e| e.to_string())?;
        finish(child, self.deadline)
    }

    fn output(&self, args: &[&str], limit: usize) -> Result<Vec<u8>, String> {
        let mut child = self.command().args(args).stdout(Stdio::piped()).spawn()
            .map_err(|e| e.to_string())?;
        let stdout = child.stdout.take().ok_or("no Git output")?;
        let reader = std::thread::spawn(move || {
            let mut out = Vec::new();
            stdout.take(limit as u64 + 1).read_to_end(&mut out).map_err(|e| e.to_string())?;
            if out.len() > limit {
                return Err("Git output exceeds the limit".into());
            }
            Ok(out)
        });
        let result = finish(child, self.deadline);
        let out = reader.join().map_err(|_| "cannot read Git output")?;
        result?;
        out
    }

    fn commit(&self, name: &str) -> Result<String, String> {
        let out = self.output(&["rev-parse", "--verify", &format!("{name}^{{commit}}")], 65)?;
        let id = std::str::from_utf8(&out).map_err(|e| e.to_string())?.trim();
        if !matches!(id.len(), 40 | 64) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid Git commit".into());
        }
        Ok(id.into())
    }

    fn manifest(&self, commit: &str) -> Result<Manifest, String> {
        let tree = self.output(&["ls-tree", "-rltz", commit], 16 << 20)?;
        let records = tree.strip_suffix(&[0]).ok_or("empty or incomplete Git tree")?;
        let mut bytes = 0;
        let mut executable = Vec::new();
        let mut has_manifest = false;
        for (index, record) in records.split(|&b| b == 0).enumerate() {
            let tab = record.iter().position(|&b| b == b'\t').ok_or("invalid Git tree entry")?;
            let mut fields = std::str::from_utf8(&record[..tab])
                .map_err(|e| e.to_string())?.split_ascii_whitespace();
            let mode = fields.next().ok_or("missing Git mode")?;
            let path = &record[tab + 1..];
            if index >= pluginfs::MAX_ENTRIES
                || path.iter().filter(|&&b| b == b'/').count() > pluginfs::MAX_DEPTH
                || path.split(|&b| b == b'/').any(|part| part.eq_ignore_ascii_case(b".git"))
            {
                return Err("invalid plugin tree".into());
            }
            match mode {
                "040000" => {}
                "100644" | "100755" => {
                    let size = fields.nth(2).and_then(|s| s.parse::<u64>().ok())
                        .ok_or("invalid Git blob size")?;
                    bytes += size.min(pluginfs::MAX_BYTES + 1);
                    if bytes > pluginfs::MAX_BYTES {
                        return Err("plugin tree exceeds the size limit".into());
                    }
                    has_manifest |= path == b"manifest.json";
                    if mode == "100755" {
                        executable.push(path);
                    }
                }
                _ => return Err("plugin tree contains a link or special file".into()),
            }
        }
        if !has_manifest {
            return Err("missing plugin manifest".into());
        }
        let text = self.output(&["show", &format!("{commit}:manifest.json")], manifest::MAX_BYTES)?;
        let manifest = manifest::parse(std::str::from_utf8(&text).map_err(|e| e.to_string())?, false)
            .map_err(|e| e.detail)?;
        let run = Path::new(&manifest.run);
        let has_entry = executable.iter().any(|path| {
            Path::new(std::ffi::OsStr::from_bytes(path))
                .components()
                .eq(run.components().filter(|part| *part != Component::CurDir))
        });
        if !has_entry || manifest.run.ends_with('/') || manifest.run.ends_with("/.") {
            return Err("plugin entry must be an executable inside its folder".into());
        }
        Ok(manifest)
    }
}

// Pin the candidate to the commit we validate, even if another fetch changes FETCH_HEAD.
pub(super) struct Update {
    head: String,
    target: String,
    pub manifest: Manifest,
}

pub(super) fn fetch(folder: &Path, deadline: Duration) -> Result<Option<Update>, String> {
    plain_repo(folder)?;
    let repo = Repo { folder, deadline };
    let head = repo.commit("HEAD")?;
    repo.run(&["fetch", "--quiet", "--no-recurse-submodules", "--no-auto-maintenance"])?;
    let target = repo.commit("FETCH_HEAD")?;
    if head == target {
        return Ok(None);
    }
    repo.run(&["merge-base", "--is-ancestor", &head, &target])?;
    let manifest = repo.manifest(&target)?;
    Ok(Some(Update { head, target, manifest }))
}

impl Update {
    pub(super) fn merge(&self, folder: &Path, deadline: Duration) -> Result<(), String> {
        plain_repo(folder)?;
        let repo = Repo { folder, deadline };
        if repo.commit("HEAD")? != self.head {
            return Err("plugin HEAD changed during fetch".into());
        }
        repo.run(&["merge", "--ff-only", "--quiet", "--no-overwrite-ignore", &self.target])
    }
}

// A clone's config is a few hundred bytes; a link, a fifo or anything past this is not read.
const CONFIG_LIMIT: u64 = 64 << 10;
const CONFIG_DEADLINE: Duration = Duration::from_secs(10);

// The plugin's own .git/config, only from a real .git folder, as a regular file read within its bound.
fn read_config(folder: &Path) -> Option<String> {
    if !fs::symlink_metadata(folder.join(".git")).ok()?.is_dir() {
        return None;
    }
    let path = folder.join(".git/config");
    if !fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let file = regfile::open_if_regular(&path, O_NOFOLLOW).ok()?;
    super::pluginfs::read_bounded(file, CONFIG_LIMIT)
}

// Sample input: [remote "origin"]\n\turl = https://github.com/mtorvik/flea-checksums
pub fn git_origin(folder: &Path) -> Option<String> {
    let text = read_config(folder)?;
    let mut in_origin = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_origin = line == "[remote \"origin\"]";
        } else if in_origin
            && let Some((key, value)) = line.split_once('=')
                && key.trim() == "url" {
                    return Some(value.trim().to_string());
                }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn plain_repo_rejects_metadata_past_the_entry_limit() {
        let dir = TestDir::new("plugin-git-metadata-entries");
        dir.dir("repo/.git");
        dir.file("repo/.git/config", "[core]\n bare = false\n");
        let metadata = dir.join("repo/.git");
        for index in 1..MAX_METADATA_ENTRIES {
            fs::File::create(metadata.join(index.to_string())).unwrap();
        }
        assert_eq!(plain_repo(&dir.join("repo")), Ok(()));
        fs::File::create(metadata.join("extra")).unwrap();
        assert_eq!(
            plain_repo(&dir.join("repo")),
            Err(format!("plugin Git metadata exceeds the {MAX_METADATA_ENTRIES}-entry limit"))
        );
    }

    #[test]
    fn plain_repo_rejects_metadata_past_the_depth_limit() {
        let dir = TestDir::new("plugin-git-metadata-depth");
        dir.dir("repo/.git");
        dir.file("repo/.git/config", "[core]\n bare = false\n");
        let repo = dir.join("repo");
        let mut metadata = repo.join(".git");
        for _ in 0..MAX_METADATA_DEPTH {
            metadata.push("nested");
            fs::create_dir(&metadata).unwrap();
        }
        assert_eq!(plain_repo(&repo), Ok(()));
        fs::create_dir(metadata.join("extra")).unwrap();
        assert_eq!(
            plain_repo(&repo),
            Err(format!("plugin Git metadata exceeds the depth limit of {MAX_METADATA_DEPTH}"))
        );
    }
}
