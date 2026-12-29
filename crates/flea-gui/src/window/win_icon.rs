//! Applies Flea's embedded Win32 icon resource (ID 1, generated from `packaging/com.thisisgm.flea.svg`)
//! to both `ICON_SMALL` (titlebar) and `ICON_BIG` (taskbar / Alt+Tab) on GPUI's `Zed::Window` HWND.

#[cfg(windows)]
pub fn apply_to_current_thread_windows() {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, GetClassNameW, GetSystemMetrics, LoadImageW, SendMessageW, ICON_BIG,
        ICON_SMALL, IMAGE_ICON, LR_SHARED, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
        WM_SETICON,
    };

    struct Icons {
        small: isize,
        big: isize,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let icons = unsafe { &*(lparam as *const Icons) };
        let mut class_buf = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32) };
        if len > 0 {
            let name = String::from_utf16_lossy(&class_buf[..len as usize]);
            if name == "Zed::Window" {
                if icons.small != 0 {
                    unsafe { SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icons.small) };
                }
                if icons.big != 0 {
                    unsafe { SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icons.big) };
                }
            }
        }
        1
    }

    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        if module.is_null() {
            return;
        }
        let sm_cx = GetSystemMetrics(SM_CXSMICON).max(16);
        let sm_cy = GetSystemMetrics(SM_CYSMICON).max(16);
        let big_cx = GetSystemMetrics(SM_CXICON).max(32);
        let big_cy = GetSystemMetrics(SM_CYICON).max(32);
        let small = LoadImageW(
            module,
            1usize as *const u16,
            IMAGE_ICON,
            sm_cx,
            sm_cy,
            LR_SHARED,
        ) as isize;
        let big = LoadImageW(
            module,
            1usize as *const u16,
            IMAGE_ICON,
            big_cx,
            big_cy,
            LR_SHARED,
        ) as isize;
        if small == 0 && big == 0 {
            return;
        }
        let icons = Icons { small, big };
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(enum_proc),
            &icons as *const Icons as LPARAM,
        );
    }
}

#[cfg(not(windows))]
pub fn apply_to_current_thread_windows() {}
