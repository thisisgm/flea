// The local wall clock a .trashinfo DeletionDate is stamped from, split out of hometrash.rs.
#[repr(C)]
pub struct WallClock {
    pub(crate) sec: i32,
    pub(crate) min: i32,
    pub(crate) hour: i32,
    pub(crate) mday: i32,
    pub(crate) mon: i32,
    pub(crate) year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: i64,
    zone: *const u8,
}

#[cfg(unix)]
unsafe extern "C" {
    fn time(t: *mut i64) -> i64;
    fn localtime_r(timep: *const i64, result: *mut WallClock) -> *mut WallClock;
}

// Shared by localized dates so both callers use the same libc declaration and struct tm layout.
pub fn local_time(timestamp: i64) -> Option<WallClock> {
    #[cfg(unix)]
    {
        let mut out = std::mem::MaybeUninit::<WallClock>::uninit();
        // SAFETY: both pointers are valid, and libc initializes the whole tm on a non-null return.
        if unsafe { localtime_r(&timestamp, out.as_mut_ptr()) }.is_null() {
            None
        } else {
            Some(unsafe { out.assume_init() })
        }
    }
    #[cfg(not(unix))]
    {
        // Howard Hinnant's civil_from_days: pure Rust UTC wall clock with zero libc dependency.
        let days = timestamp.div_euclid(86_400);
        let rem = timestamp.rem_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let mut y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        if m <= 2 {
            y += 1;
        }
        Some(WallClock {
            sec: (rem % 60) as i32,
            min: ((rem / 60) % 60) as i32,
            hour: (rem / 3600) as i32,
            mday: d as i32,
            mon: (m as i32) - 1,
            year: (y - 1900) as i32,
            wday: ((days + 4).rem_euclid(7)) as i32,
            yday: doy as i32,
            isdst: 0,
            gmtoff: 0,
            zone: std::ptr::null(),
        })
    }
}

// Properties uses the same local wall clock as the rest of the desktop, with minute precision.
pub fn modified_local(seconds: i64) -> Result<String, String> {
    let out = local_time(seconds)
        .ok_or_else(|| "Could not format the selected items' modification dates.".to_string())?;
    Ok(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        out.year + 1900,
        out.mon + 1,
        out.mday,
        out.hour,
        out.min
    ))
}

// Stamps a .trashinfo DeletionDate in local time, the way the desktop's own trash names it.
pub fn deletion_date_local() -> String {
    #[cfg(unix)]
    let now = unsafe { time(std::ptr::null_mut()) };
    #[cfg(not(unix))]
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    deletion_date_at(now)
}

// Keep the formatter independent of the clock so timezone and second boundaries have fixed oracles.
pub(crate) fn deletion_date_at(timestamp: i64) -> String {
    let Some(out) = local_time(timestamp) else {
        return "1970-01-01T00:00:00".to_string();
    };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        out.year + 1900,
        out.mon + 1,
        out.mday,
        out.hour,
        out.min,
        out.sec
    )
}
