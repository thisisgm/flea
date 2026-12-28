//! Paste and Copy As dispatch: every paste verb reads the same file selection, including the no-watcher fallback; a port of Clipboard.paste, Ops.paste, Ops.pasteLink and Ops.copyAs, with link kinds from the Paste As leaves and Copy As formats from mn1's words.
use super::clipboard::Clip;
use super::{Out, PasteAsk, Said};
use crate::i18n::I18n;
use crate::ui_logic_context_menus::copyas::{self, Format};

// Sample input: the pasteLink leaf pastes relative, pasteAbsoluteLink absolute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Relative,
    Absolute,
    Hard,
}

impl LinkKind {
    // Sample input: "pasteHardLink" or "hard" reads Hard; an unknown leaf reads None.
    pub fn parse(leaf: &str) -> Option<Self> {
        Some(match leaf {
            "pasteLink" | "relative" => Self::Relative,
            "pasteAbsoluteLink" | "absolute" => Self::Absolute,
            "pasteHardLink" | "hard" => Self::Hard,
            _ => return None,
        })
    }

    pub fn op(self) -> &'static str {
        match self {
            Self::Relative => "relative",
            Self::Absolute => "absolute",
            Self::Hard => "hard",
        }
    }
}

/// A folder opened in place that takes a paste: the listing that drew it, and what reading it answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opened {
    pub listing: usize,
    pub writable: bool,
    pub identity: Option<(u64, u64)>,
}

/// The folder a paste lands in; `opened` is None for the listed folder itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub path: String,
    pub opened: Option<Opened>,
}

/// A paste with the destination it captured and the listed folder it was asked in; the host checks that listing still stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingPaste {
    pub dest: String,
    pub listed: String,
    pub opened: Option<Opened>,
    pub link: Option<LinkKind>,
    pub force_move: bool,
}

impl PendingPaste {
    pub fn transfer(dest: &str) -> Self {
        Self { dest: dest.into(), listed: dest.into(), opened: None, link: None, force_move: false }
    }

    pub fn forced_move(dest: &str) -> Self {
        Self { dest: dest.into(), listed: dest.into(), opened: None, link: None, force_move: true }
    }

    pub fn link(dest: &str, kind: LinkKind) -> Self {
        Self { dest: dest.into(), listed: dest.into(), opened: None, link: Some(kind), force_move: false }
    }

    /// The same paste landing in a folder opened in place inside the listed one.
    pub fn into_folder(self, dest: &str, opened: Option<Opened>) -> Self {
        Self { dest: dest.into(), opened, ..self }
    }
}

/// The clock face a stamped image name is built from, so tests pin it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

// struct tm counts years from 1900.
const TM_YEAR_BASE: i32 = 1900;

// glibc's struct tm, which localtime_r fills whole; the stamp reads the six clock fields.
#[repr(C)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    _wday: i32,
    _yday: i32,
    _isdst: i32,
    _gmtoff: i64,
    _zone: *const u8,
}

#[cfg(unix)]
unsafe extern "C" {
    fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
}

// Sample input: the local wall clock at a Unix second, as the image name's stamp; None when libc cannot place it.
pub fn stamp_at(seconds: i64) -> Option<Stamp> {
    #[cfg(unix)]
    {
        let mut tm = std::mem::MaybeUninit::<Tm>::uninit();
        // SAFETY: both pointers are valid for the call, and a non-null return means tm was written whole.
        let tm = unsafe {
            if localtime_r(&seconds, tm.as_mut_ptr()).is_null() {
                return None;
            }
            tm.assume_init()
        };
        Some(Stamp {
            year: tm.year + TM_YEAR_BASE,
            month: (tm.mon + 1) as u32,
            day: tm.mday as u32,
            hour: tm.hour as u32,
            minute: tm.min as u32,
            second: tm.sec as u32,
        })
    }
    #[cfg(not(unix))]
    {
        let days = seconds.div_euclid(86_400);
        let rem = seconds.rem_euclid(86_400);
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
        Some(Stamp {
            year: y as i32,
            month: m as u32,
            day: d as u32,
            hour: (rem / 3600) as u32,
            minute: ((rem / 60) % 60) as u32,
            second: (rem % 60) as u32,
        })
    }
}

// Sample input: 2026-09-23 at 10.14.32 reads "Pasted image 2026-09-23 at 10.14.32.png".
pub fn image_name(stamp: Stamp) -> String {
    format!(
        "Pasted image {:04}-{:02}-{:02} at {:02}.{:02}.{:02}.png",
        stamp.year, stamp.month, stamp.day, stamp.hour, stamp.minute, stamp.second
    )
}

/// What Copy As decided: publish text at once, ask for paths, or stay quiet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyAsOut {
    Text(String),
    AskPaths,
    Quiet,
}

// Copy As names absolute paths, one per line, through the text clipboard, except Relative, read from base, the listed folder; nothing reaches the file clipboard.
pub fn copy_as_text(paths: &[String], format: Format, base: &str) -> Option<String> {
    if paths.is_empty() {
        return None;
    }
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    Some(copyas::lines(&refs, format, base))
}

// The answer to the rows request above, read from the base the request kept; an empty resolution stays quiet.
pub fn copy_as_resolved(list: &[String], format: Format, base: &str) -> CopyAsOut {
    match copy_as_text(list, format, base) {
        Some(text) => CopyAsOut::Text(text),
        None => CopyAsOut::Quiet,
    }
}

/// What the pane shows when a paste fires, which can be long after it was asked.
#[derive(Clone, Copy, Debug)]
pub struct Showing<'a> {
    pub path: &'a str,
    pub listing: usize,
    pub list_in_flight: bool,
    pub recent: bool,
    pub stamp: Stamp,
}

// Every paste verb reads the same file selection, including the no-watcher fallback; a paste whose destination moved, listed or entered Recent refuses instead of landing elsewhere, and one into a folder open in place needs the very listing that drew it and the directory that listing read. `image` is whether the clipboard is known to hold one.
pub fn plan(
    current: &Clip,
    image: bool,
    i18n: &I18n,
    pending: &PendingPaste,
    showing: Showing<'_>,
) -> Vec<Out> {
    use super::words;
    let unproven = pending
        .opened
        .is_some_and(|opened| opened.listing != showing.listing || opened.identity.is_none());
    // With nothing known to write, the text may still name a path, which opens from any folder.
    let path_only = unproven && !image && current.paths.is_empty() && pending.link.is_none();
    let moved = pending.listed != showing.path || showing.list_in_flight || showing.recent;
    if moved || (unproven && !path_only) {
        let said = Said { text: words::dest_changed(i18n), error: false, paste_hint: false };
        return vec![Out::Say(said)];
    }
    let held = pending.opened.and_then(|opened| opened.identity);
    if current.paths.is_empty() && pending.link.is_none() {
        // No paths: the backend pastes an image as a stamped file, or answers its own sentence.
        return vec![Out::Ask(PasteAsk::Image {
            dest: pending.dest.clone(),
            name: image_name(showing.stamp),
            held,
            path_only,
        })];
    }
    if current.paths.is_empty() {
        let said = Said { text: i18n.tr("menu.refusal.empty_clipboard"), error: false, paste_hint: false };
        return vec![Out::Say(said)];
    }
    if let Some(kind) = pending.link {
        return vec![Out::Ask(PasteAsk::Link {
            kind,
            paths: current.paths.clone(),
            dest: pending.dest.clone(),
            held,
        })];
    }
    let op = if pending.force_move || current.moving { "move" } else { "copy" };
    vec![Out::Ask(PasteAsk::Transfer {
        op: op.into(),
        paths: current.paths.clone(),
        dest: pending.dest.clone(),
        spends_cut: current.moving,
        held,
    })]
}
