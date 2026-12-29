//! Windows Known Folders (`SHGetKnownFolderPath`) and user home resolution for the Places rail.
use std::path::{Path, PathBuf};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Videos, SHGetKnownFolderPath,
};

fn win_to_flea_path(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let s = s.trim_end_matches('/');
    if s.is_empty() {
        return "/".into();
    }
    if s.len() >= 2 && s.as_bytes()[1] == b':' {
        format!("/{s}")
    } else if s.starts_with('/') {
        s.to_owned()
    } else {
        format!("/{s}")
    }
}

pub(crate) fn canonical_home() -> String {
    std::env::var("USERPROFILE")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var("HOME").ok().filter(|v| !v.is_empty()))
        .map(|raw| win_to_flea_path(Path::new(&raw)))
        .unwrap_or_default()
}

fn windows_known_folder(folder_id: &windows_sys::core::GUID) -> Option<PathBuf> {
    let mut raw: *mut u16 = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(folder_id, 0, std::ptr::null_mut(), &mut raw) };
    if hr != 0 || raw.is_null() {
        return None;
    }
    let mut len = 0usize;
    while unsafe { *raw.add(len) } != 0 {
        len += 1;
    }
    let slice = unsafe { std::slice::from_raw_parts(raw, len) };
    let path = PathBuf::from(String::from_utf16_lossy(slice));
    unsafe { CoTaskMemFree(raw as *const _) };
    path.is_dir().then_some(path)
}

pub(crate) fn dirs_text(home: &str) -> String {
    let home_win = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let specs: [(&str, &windows_sys::core::GUID, &str); 6] = [
        ("DESKTOP", &FOLDERID_Desktop, "Desktop"),
        ("DOCUMENTS", &FOLDERID_Documents, "Documents"),
        ("DOWNLOAD", &FOLDERID_Downloads, "Downloads"),
        ("PICTURES", &FOLDERID_Pictures, "Pictures"),
        ("MUSIC", &FOLDERID_Music, "Music"),
        ("VIDEOS", &FOLDERID_Videos, "Videos"),
    ];
    let mut out = String::new();
    for (role, id, fallback_name) in specs {
        let resolved = windows_known_folder(id).or_else(|| {
            home_win
                .as_ref()
                .map(|h| h.join(fallback_name))
                .filter(|p| p.is_dir())
        });
        if let Some(win_path) = resolved {
            let flea_path = win_to_flea_path(&win_path);
            if !flea_path.is_empty() && flea_path != home {
                let escaped = flea_path.replace('\\', "\\\\").replace('"', "\\\"");
                out.push_str(&format!("XDG_{role}_DIR=\"{escaped}\"\n"));
            }
        }
    }
    out
}
