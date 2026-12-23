use crate::backend::networkaddress;
use flea::terminal_launch::{self, XdgExec};
use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[path = "terminal_reaper.rs"]
mod reaper;

// The exit status ui/Opener.qml reads. 0 is a successful handoff and needs no name.
pub const FAILED: i32 = 2;

// Canonical, so a relative path and a symlink both name the one real directory the terminal sits in.
fn resolved(path: &str) -> Option<PathBuf> {
    std::fs::canonicalize(flea::bytename::view(path)).ok()
}

// xdg-terminal-exec is the OEM route: `omarchy default terminal` configures what it reads,
// and --dir= names the working directory without taking a command.
pub fn open_terminal(path: &str) -> i32 {
    let target = match resolved(path) {
        Some(p) if p.is_dir() => Some(p),
        // A file row, a dangling link included, opens in the folder that lists it, not its link target's.
        _ if flea::bytename::view(path).symlink_metadata().is_ok() => listing_folder(path),
        _ => None,
    };
    let Some(target) = target.filter(|p| p.is_dir()) else {
        // The reason is elided, never shown raw, and the path is the user's own input.
        eprintln!(
            "flea: that folder could not be opened in a terminal; check that it still exists"
        );
        return FAILED;
    };
    let terminal = terminal_launch::resolve(&target, &[], XdgExec::Separator);
    match spawn(terminal.scoped_command("terminal")) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!(
                "flea: could not open {} with {}: {error}",
                target.display(),
                terminal.program().to_string_lossy()
            );
            FAILED
        }
    }
}

// The terminal runs ssh itself: the host is one argument after --, so no shell ever reads it.
// Sample input: "gm@nas.tail.ts.net" gives ssh, --, gm@nas.tail.ts.net.
fn ssh_payload(target: &str) -> Option<[OsString; 3]> {
    let (login, host) = target.split_once('@').map_or((None, target), |(login, host)| (Some(login), host));
    (login.is_none_or(networkaddress::valid_login) && networkaddress::valid_host(host))
        .then(|| ["ssh", "--", target].map(OsString::from))
}

pub fn open_ssh(target: &str) -> i32 {
    let Some(payload) = ssh_payload(target) else {
        eprintln!("flea: that is not a host name ssh can open");
        return FAILED;
    };
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_dir());
    let home = home.unwrap_or_else(|| PathBuf::from("/"));
    let terminal = terminal_launch::resolve(&home, &payload, XdgExec::Separator);
    match spawn(terminal.scoped_command("ssh")) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("flea: could not open {}: {error}", terminal.program().to_string_lossy());
            FAILED
        }
    }
}

// A bare file name is listed in the folder flea was started in.
fn listing_folder(path: &str) -> Option<PathBuf> {
    match flea::bytename::view(path).parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.canonicalize().ok(),
        _ => resolved("."),
    }
}

pub(crate) fn open_argv(
    batch: &mut terminal_launch::CommandBatch,
    scope: &mut flea::app_scope::Batch,
    directory: &Path,
    argv: &[String],
) -> std::io::Result<()> {
    if argv.is_empty() {
        return Err(std::io::Error::other("empty terminal action"));
    }
    let target = directory.canonicalize()?;
    let payload: Vec<_> = flea::bytename::args(argv)
        .map(std::borrow::Cow::into_owned)
        .collect();
    let label = Path::new(&payload[0])
        .file_name()
        .map_or("terminal".into(), std::ffi::OsStr::to_string_lossy);
    let terminal = batch.resolve(&target, &payload);
    spawn(terminal.scoped_command_in_batch(&label, std::env::var_os("PATH").as_deref(), scope))
}

fn spawn(mut terminal: Command) -> io::Result<()> {
    detach(&mut terminal);
    reaper::spawn(&mut terminal)
}

// The guards every program Flea starts and does not wait for carries; src/update.rs hands its updater the same.
pub fn detach(child: &mut Command) {
    // One helper owns the environment, so a new guard reaches every launcher at once; see src/open.rs.
    crate::open::prepare(child);
    // The child outlives us, so an inherited pipe would kill it on its first write; see AGENTS.md "Opening a file".
    child.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Its own process group, so nothing that later kills Flea's group reaches the child.
    child.process_group(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn a_folder_that_is_not_utf8_opens_as_itself_and_a_file_in_it_opens_there() {
        use std::os::unix::ffi::OsStrExt;
        let dir = crate::backend::testdir::TestDir::new("terminal-raw");
        let folder = dir.join("real").with_file_name(OsStr::from_bytes(b"d\xff"));
        std::fs::create_dir(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        let file = folder.join(OsStr::from_bytes(b"f\xfe.txt"));
        std::fs::write(&file, "x").unwrap();
        let text = |path: &Path| flea::bytename::path_text(path).into_owned();
        assert_eq!(resolved(&text(&folder)).as_ref(), Some(&folder));
        assert_eq!(listing_folder(&text(&file)).as_ref(), Some(&folder));
    }

    #[test]
    fn an_ssh_host_is_one_argument_after_the_option_terminator() {
        let payload = ssh_payload("gm@nas.tail.ts.net").unwrap();
        assert_eq!(payload, ["ssh", "--", "gm@nas.tail.ts.net"]);
        assert!(ssh_payload("100.64.0.7").is_some());
        for bad in ["", "-oProxyCommand=id", "nas;id", "$(id)", "a b", "@nas", "-l@nas", "gm@", "a@b@c", "nas/x"] {
            assert!(ssh_payload(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn a_detached_child_loses_every_tear_off_variable() {
        let mut child = Command::new(std::env::current_exe().unwrap());
        for name in crate::tearoff::ENV {
            child.env(name, "stale");
        }
        detach(&mut child);
        for name in crate::tearoff::ENV {
            let entry = child.get_envs().find(|(key, _)| *key == OsStr::new(name));
            assert_eq!(entry, Some((OsStr::new(name), None)), "{name} survived detach");
        }
    }
}
