//! Handing a file, a folder or an address to the shell.
use super::paths::{from_wide, wide};
use std::ffi::{OsStr, OsString};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;

#[link(name = "winspool")]
unsafe extern "system" {
    fn GetDefaultPrinterW(name: *mut u16, len: *mut u32) -> i32;
}

/// Answers up to 32 are errors.
const LAST_ERROR: isize = 32;

pub fn execute(verb: &str, target: &OsStr) -> bool {
    let (verb, target) = (wide(verb), wide(target));
    let none = std::ptr::null();
    let ran = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            none,
            none,
            SW_SHOW,
        )
    };
    ran as isize > LAST_ERROR
}

pub fn reveal(path: &Path) {
    // Explorer reads its own command line and wants only the path quoted, not the whole argument.
    let mut select = OsString::from("/select,\"");
    select.push(path);
    select.push("\"");
    let _ = Command::new("explorer.exe").raw_arg(select).spawn();
}

pub fn terminal(dir: &Path) {
    let started = Command::new("wt.exe").arg("-d").arg(dir).spawn().is_ok();
    if !started {
        let shell = |program: &str| {
            Command::new(program)
                .arg("-NoExit")
                .current_dir(dir)
                .spawn()
        };
        let _ = shell("pwsh.exe").or_else(|_| shell("powershell.exe"));
    }
}

pub fn default_printer() -> Option<String> {
    let mut name = [0u16; 256];
    let mut len = name.len() as u32;
    (unsafe { GetDefaultPrinterW(name.as_mut_ptr(), &mut len) } != 0).then(|| from_wide(&name))
}
