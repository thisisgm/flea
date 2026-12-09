use crate::gui;
use crate::paths;

// flea --unlock <device>: opens the unlock dialog a locked rail row opens; the passphrase is never argv.
pub const ENV: &str = "FLEA_UNLOCK";

// The exit code when argv names --unlock, or None to keep dispatching; one line in main() reaches it.
pub fn dispatch(args: &[String]) -> Option<i32> {
    if args.get(1).map(String::as_str) != Some("--unlock") {
        return None;
    }
    Some(if args.len() == 3 {
        run(&args[2])
    } else {
        crate::usage("--unlock takes one device path under /dev")
    })
}

// Sample input: "/dev/sdb1", the LUKS container to unlock.
pub fn validate(device: &str) -> Result<String, String> {
    // A dot-dot part would leave /dev, so it is refused however the path starts.
    if device.starts_with("/dev/") && device.len() > 5 && !device.contains('\n')
        && !device.split('/').any(|part| part == "..") {
        return Ok(device.to_string());
    }
    Err("flea: --unlock takes one device path under /dev".to_string())
}

pub fn run(device: &str) -> i32 {
    let target = match validate(device) {
        Ok(d) => d,
        Err(message) => {
            eprintln!("{}", message);
            return 2;
        }
    };
    if gui::reject_legacy_frontend() {
        return 2;
    }
    if let Some(sentence) = cannot_unlock(&target) {
        eprintln!("flea: {}", sentence);
        return 1;
    }
    if !paths::has_display() {
        eprintln!("flea: there is no graphical session to open a window in");
        return 2;
    }
    gui::exec_gpui_unlock(&target)
}

// A FileVault volume gets the rail's refusal sentence before the loader can open the card.
fn cannot_unlock(device: &str) -> Option<String> {
    use flea::ui_logic_device_rail::{devices, encrypted};
    let listing = match lsblk_listing() {
        Ok(listing) => listing,
        Err(why) => {
            eprintln!("flea: {why}, so the FileVault check is skipped");
            return None;
        }
    };
    // A /dev/disk/by-label or by-uuid link names the partition lsblk lists by its own /dev path.
    let real = std::fs::canonicalize(device).ok();
    let row = devices::parse_devices(&String::from_utf8_lossy(&listing), true)
        .into_iter()
        .find(|row| {
            (row.device == device || real.as_deref() == Some(std::path::Path::new(&row.device)))
                && row.locked
                && encrypted::cannot_unlock(&row.fstype)
        })?;
    Some(flea::i18n::I18n::default().tr_args("device.unlock.filevault", &[&row.label]))
}

// A drive stuck in the kernel can hold lsblk for good; the card must still open after this.
const LSBLK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

// lsblk's JSON listing, or the reason there is none; a listing that never comes is left to its thread.
fn lsblk_listing() -> Result<Vec<u8>, String> {
    use std::process::{Command, Stdio};
    use std::sync::mpsc::RecvTimeoutError;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Some((program, args)) = flea::ui_logic_device_rail::devices::LSBLK_ARGV.split_first()
        {
            let output = Command::new(program)
                .args(args)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output();
            let _ = send.send(output);
        }
    });
    match receive.recv_timeout(LSBLK_TIMEOUT) {
        Ok(Ok(output)) if output.status.success() => Ok(output.stdout),
        Ok(Ok(output)) => Err(format!("lsblk exited with {}", output.status)),
        Ok(Err(error)) => Err(format!("lsblk did not start: {error}")),
        Err(RecvTimeoutError::Timeout) => Err(format!(
            "lsblk did not answer within {} s",
            LSBLK_TIMEOUT.as_secs()
        )),
        Err(RecvTimeoutError::Disconnected) => Err("lsblk has no command line".to_string()),
    }
}

#[cfg(test)]
#[path = "unlock_filevault_tests.rs"]
mod filevault_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_device_node_under_dev_is_taken() {
        assert_eq!(validate("/dev/sdb1"), Ok("/dev/sdb1".to_string()));
        assert_eq!(validate("/dev/mapper/luks-vault"), Ok("/dev/mapper/luks-vault".to_string()));
    }

    #[test]
    fn anything_else_names_the_shape() {
        for bad in ["", "/etc/passwd", "sdb1", "dev/sdb1", "/dev/", "/dev/sdb1\n", "/dev/../etc/passwd",
                    "/dev/sda/../../etc/passwd", "/dev/mapper/../sda"] {
            let message = validate(bad).expect_err("the device must be refused");
            assert!(message.contains("--unlock"), "{} should name {}, got {}", bad, "--unlock", message);
        }
    }
}
