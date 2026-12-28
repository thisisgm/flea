//! Programs the registry offers for a file type.
use super::paths::{from_wide, wide};
use crate::native::platform::App;
use std::path::Path;
use std::process::Command;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CLASSES_ROOT,
    HKEY_CURRENT_USER, KEY_READ, REG_EXPAND_SZ, REG_SZ,
};

const SYSTEM_DEFAULT: &str = "windows-default";

fn reg_read_sz(root: HKEY, subkey: &str, value_name: Option<&str>) -> Option<String> {
    let subkey_w = wide(subkey);
    let mut hkey: HKEY = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) } != 0 {
        return None;
    }
    let val_w = value_name.map(wide);
    let mut reg_type = 0u32;
    let mut bytes = 0u32;
    let st = unsafe {
        RegQueryValueExW(
            hkey,
            val_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            std::ptr::null_mut(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut bytes,
        )
    };
    if st != 0 || bytes < 2 || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ) {
        unsafe { RegCloseKey(hkey) };
        return None;
    }
    let mut buf = vec![0u16; (bytes as usize + 1) / 2];
    let st2 = unsafe {
        RegQueryValueExW(
            hkey,
            val_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            std::ptr::null_mut(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut bytes,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if st2 != 0 {
        return None;
    }
    let s = from_wide(&buf);
    (!s.is_empty()).then_some(s)
}

pub fn for_file(path: &Path) -> Vec<App> {
    let mut out = vec![App {
        id: SYSTEM_DEFAULT.into(),
        label: "Windows Default App".into(),
        is_default: true,
    }];
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return out;
    };
    let dot_ext = format!(".{}", ext.to_ascii_lowercase());
    let mut seen_progids = Vec::new();

    // UserChoice default ProgId
    let uc_key = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{dot_ext}\UserChoice"
    );
    if let Some(progid) = reg_read_sz(HKEY_CURRENT_USER, &uc_key, Some("ProgId")) {
        seen_progids.push((progid, true));
    }

    // HKCR\.ext default ProgId
    if let Some(progid) = reg_read_sz(HKEY_CLASSES_ROOT, &dot_ext, None) {
        if !seen_progids
            .iter()
            .any(|(p, _)| p.eq_ignore_ascii_case(&progid))
        {
            seen_progids.push((progid, seen_progids.is_empty()));
        }
    }

    // HKCR\.ext\OpenWithProgids value names
    let owp_key = wide(&format!(r"{dot_ext}\OpenWithProgids"));
    let mut hkey: HKEY = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, owp_key.as_ptr(), 0, KEY_READ, &mut hkey) } == 0 {
        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let rc = unsafe {
                RegEnumValueW(
                    hkey,
                    idx,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if rc != 0 || idx >= 16 {
                break;
            }
            let progid = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if !progid.is_empty()
                && !seen_progids
                    .iter()
                    .any(|(p, _)| p.eq_ignore_ascii_case(&progid))
            {
                seen_progids.push((progid, false));
            }
            idx += 1;
        }
        unsafe { RegCloseKey(hkey) };
    }

    for (progid, is_def) in seen_progids {
        let cmd_key = format!(r"{progid}\shell\open\command");
        if reg_read_sz(HKEY_CLASSES_ROOT, &cmd_key, None).is_some() {
            let label =
                reg_read_sz(HKEY_CLASSES_ROOT, &progid, None).unwrap_or_else(|| progid.clone());
            if is_def && !out.is_empty() {
                out[0].is_default = false;
            }
            out.push(App {
                id: progid,
                label,
                is_default: is_def,
            });
        }
    }
    out
}

/// The program a registered open command starts. Sample input: `"C:\Apps\a.exe" --open "%1"`.
fn program(command: &str) -> Option<&str> {
    let command = command.trim();
    let program = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next(),
        None => command.split_whitespace().next(),
    };
    program.filter(|program| !program.is_empty())
}

pub fn launch(app: &str, file: &Path) {
    let command = match app {
        SYSTEM_DEFAULT => None,
        app => reg_read_sz(
            HKEY_CLASSES_ROOT,
            &format!(r"{app}\shell\open\command"),
            None,
        ),
    };
    let started = command
        .as_deref()
        .and_then(program)
        .map(|program| Command::new(program).arg(file).spawn());
    if !matches!(started, Some(Ok(_))) {
        super::shell::execute("open", file.as_os_str());
    }
}

#[cfg(test)]
#[test]
fn the_program_comes_out_of_an_open_command() {
    assert_eq!(
        program(r#""C:\My Apps\a.exe" --open "%1""#),
        Some(r"C:\My Apps\a.exe")
    );
    assert_eq!(program(r"C:\a.exe %1"), Some(r"C:\a.exe"));
    assert_eq!(program("  "), None);
}
