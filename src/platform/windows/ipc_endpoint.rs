//! Windows loopback TCP IPC endpoint matching `ipc::endpoint`.
use std::fs;
use std::io;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

const PICKER: &str = "picker-";

pub fn uid() -> u32 {
    0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerCred {
    pub uid: u32,
    pub pid: i32,
}

pub fn verify_peer(_stream: &TcpStream) -> io::Result<PeerCred> {
    Ok(PeerCred {
        uid: 0,
        pid: std::process::id() as i32,
    })
}

pub fn runtime() -> io::Result<PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("flea")
        .join("ipc");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn validate_runtime(root: &Path) -> io::Result<()> {
    fs::create_dir_all(root)
}

pub fn directory(root: &Path) -> io::Result<PathBuf> {
    let dir = root.join("flea");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        ok && code == (STILL_ACTIVE as u32)
    }
}

pub fn prune(directory: &Path) -> io::Result<()> {
    let Ok(rd) = fs::read_dir(directory) else {
        return Ok(());
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".sock") {
            continue;
        }
        let stem = name.trim_end_matches(".sock").trim_start_matches(PICKER);
        if let Ok(pid) = stem.parse::<u32>() {
            if !alive(pid) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(())
}

fn list_role(root: &Path, picker: bool) -> io::Result<Vec<(u32, PathBuf)>> {
    let dir = directory(root)?;
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".sock") {
                continue;
            }
            let is_picker = name.starts_with(PICKER);
            if is_picker != picker {
                continue;
            }
            let stem = name.trim_end_matches(".sock").trim_start_matches(PICKER);
            if let Ok(pid) = stem.parse::<u32>() {
                out.push((pid, entry.path()));
            }
        }
    }
    Ok(out)
}

pub fn instances(root: &Path) -> io::Result<Vec<(u32, PathBuf)>> {
    list_role(root, false)
}

pub fn pickers(root: &Path) -> io::Result<Vec<(u32, PathBuf)>> {
    list_role(root, true)
}

pub struct Endpoint {
    pub listener: TcpListener,
    pub path: PathBuf,
}

impl Endpoint {
    pub fn bind(root: &Path) -> io::Result<Self> {
        Self::bind_as(root, "")
    }
    pub fn bind_picker(root: &Path) -> io::Result<Self> {
        Self::bind_as(root, PICKER)
    }
    fn bind_as(root: &Path, role: &str) -> io::Result<Self> {
        let dir = directory(root)?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let path = dir.join(format!("{role}{}.sock", std::process::id()));
        fs::write(&path, port.to_string())?;
        Ok(Self { listener, path })
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
