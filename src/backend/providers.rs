// Menu capability discovery reads metadata only; provider status runs on explicit UI entry.
use crate::json::escape;
use flea::bytename::ExactText as _;
use flea::{runtime_program, taildrop_send};
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};

fn command(name: &str, paths: &[PathBuf]) -> (bool, String, String) {
    const ENOTDIR: i32 = 20;
    let mut unavailable = None;
    for directory in paths {
        let path = directory.join(name);
        match path.metadata() {
            Ok(meta) if meta.is_file() && runtime_program::can_execute(&path) => {
                return (true, path.exact_text().into_owned(), String::new())
            }
            Ok(_) => unavailable = Some(format!("{} is not executable.", path.display())),
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    || error.raw_os_error() == Some(ENOTDIR) =>
            {
                if path.symlink_metadata().is_ok() {
                    unavailable = Some(format!(
                        "{} is a link to an item that is gone.",
                        path.display()
                    ));
                }
            }
            Err(error) => {
                unavailable = Some(format!(
                    "Could not inspect {}: {}.",
                    path.display(),
                    crate::error::io_message(&error)
                ))
            }
        }
    }
    match unavailable {
        Some(reason) => (true, String::new(), reason),
        None => (false, String::new(), format!("{} is not installed.", name)),
    }
}

fn command_json(name: &str, paths: &[PathBuf]) -> String {
    capability_json(&command(name, paths))
}

fn capability_json((installed, command, reason): &(bool, String, String)) -> String {
    format!(
        r#"{{"installed":{},"command":"{}","reason":"{}"}}"#,
        installed,
        escape(command),
        escape(reason)
    )
}

fn taildrop_sender(paths: &[PathBuf], stock: &(bool, String, String)) -> (bool, String, String) {
    let omarchy = command(taildrop_send::OMARCHY, paths);
    if omarchy.1.is_empty() && !stock.1.is_empty() {
        // The GUI only reads this as a sender being there; the taildrop job finds the program itself.
        return (true, taildrop_send::GUI_SENDER.into(), String::new());
    }
    omarchy
}

// Directive 71: what Flea can drive is localsend-cli, not the app's own window, so the row is offered
// when that is on PATH. The helper still takes a list, because a rename upstream is one name away.
fn command_json_any(names: &[&str], paths: &[PathBuf]) -> String {
    let mut answer = (false, String::new(), String::new());
    for name in names {
        answer = command(name, paths);
        if answer.0 && !answer.1.is_empty() { break; }
    }
    if !answer.0 { answer.2 = format!("{} is not installed.", names.join(" or ")); }
    format!(r#"{{"installed":{},"command":"{}","reason":"{}"}}"#, answer.0, escape(&answer.1), escape(&answer.2))
}

pub(crate) fn localsend_command() -> Result<String, String> {
    let paths: Vec<_> = std::env::var_os("PATH")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    let (_, program, reason) = command(super::localsend::COMMAND, &paths);
    if program.is_empty() {
        return Err(reason);
    }
    Ok(program)
}

fn dropbox_info(path: &Path) -> Result<String, String> {
    // Account metadata is small; refuse oversized or non-regular input without reading a tree or blocking on a FIFO.
    const MAX_ACCOUNT_BYTES: u64 = 64 * 1024;
    let file = match super::regfile::open_if_regular(path, 0) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(error) => return Err(format!("Could not read Dropbox account: {}.", crate::error::io_message(&error))),
    };
    let mut text = String::new();
    file.take(MAX_ACCOUNT_BYTES + 1).read_to_string(&mut text)
        .map_err(|error| format!("Could not read Dropbox account: {}.", crate::error::io_message(&error)))?;
    if text.len() as u64 > MAX_ACCOUNT_BYTES { return Err("Dropbox account metadata is too large.".into()); }
    Ok(text)
}

// Sample input: Some("/home/gm") reads /home/gm/.dropbox/info.json; None, with no home to look in, is an error.
fn account_info(home: Option<std::ffi::OsString>) -> Result<String, String> {
    home.ok_or_else(|| "The Dropbox account folder is unavailable.".to_string())
        .and_then(|home| dropbox_info(&PathBuf::from(home).join(".dropbox/info.json")))
}

fn flux_capability(path: Option<&OsStr>) -> (bool, String, String) {
    let name = OsStr::new(flea::ui_logic_send_share::flux::COMMAND);
    match runtime_program::find_in(name, path) {
        Some(path) => (true, path.exact_text().into_owned(), String::new()),
        None => (false, String::new(), "flux-cli is not installed.".into()),
    }
}

pub(crate) fn facts() -> String {
    // Sample input: PATH="/usr/local/bin:/usr/bin" probes each directory in order.
    let path = std::env::var_os("PATH");
    let paths: Vec<PathBuf> = path.as_ref()
        .map(|value| std::env::split_paths(value).collect())
        .unwrap_or_default();
    let info = account_info(std::env::var_os("HOME"));
    let (text, error) = match info {
        Ok(text) => (text, String::new()),
        Err(error) => (String::new(), error),
    };
    let stock = command(taildrop_send::STOCK, &paths);
    let sender = taildrop_sender(&paths, &stock);
    format!(
        r#"{{"taildrop":{},"taildropSend":{},"localsend":{},"rclone":{},"dropbox":{},"airdrop":{},"flux":{},"dropboxInfo":"{}","dropboxError":"{}"}}"#,
        capability_json(&stock),
        capability_json(&sender),
        command_json_any(&[super::localsend::COMMAND], &paths),
        command_json("rclone", &paths),
        command_json("dropbox-cli", &paths),
        capability_json(&match flea::ui_logic_send_share::airdrop::discover() {
            Some(path) => (true, path, String::new()),
            None => (
                false,
                String::new(),
                "The bundled flea-airdrop executable is missing.".into()
            ),
        }),
        capability_json(&flux_capability(path.as_deref())),
        escape(&text),
        escape(&error)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn flux_provider_needs_an_executable_flux_cli_on_path() {
        let root = TestDir::new("flux-provider");
        let path = root.path().as_os_str();
        root.script("flux", "#!/bin/sh\nexit 0\n");
        assert!(!flux_capability(Some(path)).0);
        root.file("flux-cli", "exit 0\n");
        assert!(!flux_capability(Some(path)).0);
        let cli = root.script("flux-cli", "#!/bin/sh\nexit 0\n");
        assert_eq!(flux_capability(Some(path)), (true, cli.exact_text().into_owned(), String::new()));
    }

    #[test]
    fn taildrop_advertises_an_executable_with_the_existing_sender_contract() {
        let root = TestDir::new("taildrop-provider");
        let paths = [root.path().to_path_buf()];
        let stock = command(taildrop_send::STOCK, &paths);
        assert!(!taildrop_sender(&paths, &stock).0);

        root.script(taildrop_send::STOCK, "#!/bin/sh\nexit 0\n");
        let stock = command(taildrop_send::STOCK, &paths);
        let sender = taildrop_sender(&paths, &stock);
        assert_eq!(
            sender,
            (true, taildrop_send::GUI_SENDER.into(), String::new())
        );

        let omarchy = root.script(taildrop_send::OMARCHY, "#!/bin/sh\nexit 0\n");
        let sender = taildrop_sender(&paths, &stock);
        assert_eq!(
            sender,
            (true, omarchy.to_str().unwrap().into(), String::new())
        );
    }

    #[test]
    fn absence_and_an_unusable_installation_remain_distinct() {
        let root = TestDir::new("providers");
        let paths = vec![root.path().to_path_buf()];
        assert!(!command("tailscale", &paths).0);
        let binary = root.file("tailscale", "exit 0\n");
        let result = command("tailscale", &paths);
        assert!(result.0 && result.1.is_empty() && result.2.contains("not executable"));
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o641)).unwrap();
        let fallback = root.dir("fallback");
        let available = root.executable("fallback/tailscale", b"#!/bin/sh\nexit 0\n", 0o700);
        let result = command("tailscale", &[paths[0].clone(), fallback]);
        assert_eq!(
            result,
            (true, available.to_str().unwrap().into(), String::new())
        );
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(command("tailscale", &paths), (true, binary.to_string_lossy().into_owned(), String::new()));
        assert_eq!(dropbox_info(&root.join("missing.json")).unwrap(), "");
        assert!(dropbox_info(&root.dir("directory")).unwrap_err().contains("Could not read"));
        let info = root.file("info.json", r#"{"personal":{"path":"/example/Dropbox"}}"#);
        assert!(dropbox_info(&info).unwrap().contains("personal"));
        std::fs::write(&info, vec![b' '; 64 * 1024 + 1]).unwrap();
        assert!(dropbox_info(&info).unwrap_err().contains("too large"));
    }

    #[test]
    fn a_link_to_an_item_that_is_gone_says_so_and_a_missing_home_names_the_account_folder() {
        let root = TestDir::new("providers-dangling");
        let paths = vec![root.path().to_path_buf()];
        std::os::unix::fs::symlink(root.join("gone"), root.join("tailscale")).unwrap();
        assert_eq!(command("tailscale", &paths).2, format!("{} is a link to an item that is gone.", root.join("tailscale").display()));
        assert_eq!(account_info(None).unwrap_err(), "The Dropbox account folder is unavailable.");
    }

    // Directive 71: the row is offered when localsend-cli is on PATH, which is what the backend
    // drives; the app's own window is never opened, so its wrapper is not what this looks for.
    #[test]
    fn the_row_waits_for_the_cli_the_backend_can_actually_drive() {
        let root = TestDir::new("localsend");
        let paths = vec![root.path().to_path_buf()];
        let absent = command_json_any(&["localsend-cli"], &paths);
        assert!(absent.contains(r#""installed":false"#), "{}", absent);
        assert!(absent.contains("localsend-cli is not installed."), "{}", absent);
        // The app's own wrapper is not the CLI, and a box with only that one offers no row.
        let app = root.file("localsend", "exit 0\n");
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(command_json_any(&["localsend-cli"], &paths).contains(r#""installed":false"#));
        let cli = root.file("localsend-cli", "exit 0\n");
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        let found = command_json_any(&["localsend-cli"], &paths);
        assert!(found.contains(r#""installed":true"#), "{}", found);
        assert!(found.contains(&escape(&cli.to_string_lossy())), "{}", found);
    }
}
