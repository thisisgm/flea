//! Native Windows drive & volume enumeration fast-path for `device_rail` (counterpart to Linux `gio_dbus`).
//! Enumerates mounted drives directly via Win32 (`GetLogicalDrives`, `GetDriveTypeW`,
//! `GetVolumeInformationW`, `GetDiskFreeSpaceExW`) without spawning any child processes.

use super::process::{Control, Event, Job, Outcome, MISSING};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::Ordering;
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_0020;
const IOCTL_STORAGE_MEDIA_REMOVAL: u32 = 0x002D_4804;
const IOCTL_STORAGE_EJECT_MEDIA: u32 = 0x002D_4808;

/// Safely locks, dismounts, and ejects a Windows removable volume (e.g. `E:` or `/E:`) via `DeviceIoControl`.
fn eject_windows_volume(dev_arg: &str) -> Result<(), String> {
    let cleaned = dev_arg.trim().trim_start_matches('/');
    let letter = cleaned
        .chars()
        .next()
        .filter(|c| c.is_ascii_alphabetic())
        .ok_or_else(|| format!("Invalid Windows drive identifier: {dev_arg}"))?
        .to_ascii_uppercase();
    let vol_path = format!(r"\\.\{letter}:");
    let vol_w: Vec<u16> = OsStr::new(&vol_path).encode_wide().chain(Some(0)).collect();

    let handle = unsafe {
        CreateFileW(
            vol_w.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(format!(
            "Could not open volume {letter}: for eject ({}).",
            std::io::Error::last_os_error()
        ));
    }

    let mut returned = 0u32;
    let locked = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_LOCK_VOLUME,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if locked == 0 {
        let err = std::io::Error::last_os_error();
        unsafe { CloseHandle(handle) };
        return Err(format!("Volume {letter}: is currently in use ({err})."));
    }

    let _ = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_DISMOUNT_VOLUME,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    let allow_removal: u8 = 0;
    let _ = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_MEDIA_REMOVAL,
            &allow_removal as *const u8 as *const _,
            1,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    let ejected = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_EJECT_MEDIA,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    unsafe { CloseHandle(handle) };
    if ejected == 0 {
        return Err(format!(
            "Could not eject volume {letter}: ({}).",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn windows_lsblk_json() -> String {
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;
    const DRIVE_CDROM: u32 = 5;

    let mask = unsafe { GetLogicalDrives() };
    let mut devices = Vec::new();
    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let root_w: Vec<u16> = OsStr::new(&root).encode_wide().chain(Some(0)).collect();
        let dtype = unsafe { GetDriveTypeW(root_w.as_ptr()) };
        let (rm, ro, tran, fallback) = match dtype {
            DRIVE_REMOVABLE => (true, false, "usb", format!("USB Drive ({letter}:)")),
            DRIVE_FIXED => (false, false, "sata", format!("Local Disk ({letter}:)")),
            DRIVE_REMOTE => (false, false, "net", format!("Network Drive ({letter}:)")),
            DRIVE_CDROM => (true, true, "sata", format!("CD/DVD ({letter}:)")),
            _ => continue,
        };

        let mut vol_buf = [0u16; 128];
        let mut fs_buf = [0u16; 64];
        let info_ok = unsafe {
            GetVolumeInformationW(
                root_w.as_ptr(),
                vol_buf.as_mut_ptr(),
                vol_buf.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs_buf.as_mut_ptr(),
                fs_buf.len() as u32,
            )
        };
        if info_ok == 0 && (dtype == DRIVE_REMOVABLE || dtype == DRIVE_CDROM) {
            continue;
        }
        let wide_str = |buf: &[u16]| -> String {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            String::from_utf16_lossy(&buf[..len])
        };
        let vol = if info_ok != 0 {
            wide_str(&vol_buf)
        } else {
            String::new()
        };
        let fstype = if info_ok != 0 {
            wide_str(&fs_buf)
        } else {
            String::new()
        };
        let label = if vol.trim().is_empty() {
            fallback
        } else {
            format!("{} ({letter}:)", vol.trim())
        };

        let mut avail = 0u64;
        let mut total = 0u64;
        let mut free = 0u64;
        let _ = unsafe { GetDiskFreeSpaceExW(root_w.as_ptr(), &mut avail, &mut total, &mut free) };

        let mount = format!("/{letter}:");
        let dev = format!("{letter}:");
        devices.push(format!(
            r#"{{"name":"{}","path":"{}","label":"{}","mountpoints":["{}"],"fsroots":["/"],"rm":{},"ro":{},"tran":"{}","size":{},"type":"part","model":"{}","fstype":"{}","fsver":"","parttypename":"","parttype":"","pttype":"","partn":null,"uuid":""}}"#,
            flea::json::escape(&dev),
            flea::json::escape(&dev),
            flea::json::escape(&label),
            flea::json::escape(&mount),
            rm,
            ro,
            tran,
            total,
            flea::json::escape(&dev),
            flea::json::escape(&fstype),
        ));
    }
    format!(r#"{{"blockdevices":[{}]}}"#, devices.join(","))
}

pub(super) fn run_fast_or(
    job: Job,
    control: &Control,
    send: &async_channel::Sender<Event>,
    fallback: fn(Job, &Control, &async_channel::Sender<Event>),
) {
    if control.kill.load(Ordering::SeqCst) {
        let _ = send.send_blocking(Event::Exited(Outcome::code(-1)));
        return;
    }
    match job.argv.first().map(String::as_str) {
        Some("lsblk") => {
            let _ = send.send_blocking(Event::Started);
            let _ = send.send_blocking(Event::Exited(Outcome {
                code: 0,
                stdout: windows_lsblk_json(),
                stderr: String::new(),
            }));
        }
        Some("udisksctl") => {
            let _ = send.send_blocking(Event::Started);
            let sub = job.argv.get(1).map(String::as_str).unwrap_or("");
            let dev = job
                .argv
                .iter()
                .position(|a| a == "-b")
                .and_then(|i| job.argv.get(i + 1))
                .map(String::as_str)
                .unwrap_or("");
            if matches!(sub, "unmount" | "power-off") && !dev.is_empty() {
                match eject_windows_volume(dev) {
                    Ok(()) => {
                        let _ = send.send_blocking(Event::Exited(Outcome {
                            code: 0,
                            stdout: format!("Ejected {dev}\n"),
                            stderr: String::new(),
                        }));
                    }
                    Err(err) => {
                        let _ = send.send_blocking(Event::Exited(Outcome {
                            code: 1,
                            stdout: String::new(),
                            stderr: err,
                        }));
                    }
                }
            } else {
                let _ = send.send_blocking(Event::Exited(Outcome::code(0)));
            }
        }
        Some("gio") => {
            let _ = send.send_blocking(Event::Exited(Outcome {
                code: MISSING,
                stdout: String::new(),
                stderr: String::new(),
            }));
        }
        _ => fallback(job, control, send),
    }
}
