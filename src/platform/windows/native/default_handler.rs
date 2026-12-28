//! Flea as the folder handler, for this user alone. Explorer's own `open` verb is never touched, so
//! switching it off leaves nothing behind.
use super::paths::wide;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

fn reg_set_sz(subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
    let subkey_w = wide(subkey);
    let mut hkey: HKEY = std::ptr::null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        )
    };
    if status != 0 {
        return Err(format!("RegCreateKeyExW({subkey}) failed with {status}"));
    }
    let val_w = value_name.map(wide);
    let data_w = wide(data);
    let set_status = unsafe {
        RegSetValueExW(
            hkey,
            val_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            0,
            REG_SZ,
            data_w.as_ptr() as *const u8,
            (data_w.len() * 2) as u32,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if set_status != 0 {
        return Err(format!("RegSetValueExW({subkey}) failed with {set_status}"));
    }
    Ok(())
}

pub fn set(on: bool) -> Result<(), String> {
    if !on {
        let shell_w = wide(r"Software\Classes\Directory\shell");
        let mut hkey: HKEY = std::ptr::null_mut();
        if unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                shell_w.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            )
        } == 0
        {
            unsafe {
                RegDeleteValueW(hkey, std::ptr::null());
                RegCloseKey(hkey);
            }
        }
        let sub1 = wide(r"Software\Classes\Directory\shell\flea");
        let sub2 = wide(r"Software\Classes\Directory\Background\shell\flea");
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, sub1.as_ptr());
            RegDeleteTreeW(HKEY_CURRENT_USER, sub2.as_ptr());
        }
        return Ok(());
    }

    let gui_str = crate::native::window().to_string_lossy().into_owned();
    let icon_val = format!("{gui_str},0");
    let cmd_dir = format!("\"{gui_str}\" \"%1\"");
    let cmd_bg = format!("\"{gui_str}\" \"%V\"");

    let steps = [
        reg_set_sz(
            r"Software\Classes\Directory\shell\flea",
            None,
            "Open with Flea",
        ),
        reg_set_sz(
            r"Software\Classes\Directory\shell\flea",
            Some("Icon"),
            &icon_val,
        ),
        reg_set_sz(
            r"Software\Classes\Directory\shell\flea\command",
            None,
            &cmd_dir,
        ),
        reg_set_sz(
            r"Software\Classes\Directory\Background\shell\flea",
            None,
            "Open in Flea",
        ),
        reg_set_sz(
            r"Software\Classes\Directory\Background\shell\flea",
            Some("Icon"),
            &icon_val,
        ),
        reg_set_sz(
            r"Software\Classes\Directory\Background\shell\flea\command",
            None,
            &cmd_bg,
        ),
        reg_set_sz(r"Software\Classes\Directory\shell", None, "flea"),
    ];
    steps.into_iter().collect()
}
