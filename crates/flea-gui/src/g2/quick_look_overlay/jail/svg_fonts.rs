//! Latin system font fallback for the sandboxed preview worker's `SvgRenderer`.
//!
//! `gpui::SvgRenderer::new` expects bundled `"IBM Plex Sans"` / `"Lilex"` faces from its
//! `AssetSource` whenever `fontdb`'s generic families fail to resolve; without them, `fontdb`
//! falls through to `ids.first()` (`Standard Symbols PS` on Arch/Omarchy). This module resolves
//! installed Latin sans-serif and monospace system fonts in one Fontconfig pass (verified by
//! actual Latin glyph coverage and Swash outlines), with Flea's embedded `JetBrains Mono NL Regular`
//! as the deterministic last-resort fallback so symbol fallback is never reachable. Each resolved
//! buffer is moved once into GPUI's `fontdb`, leaving zero font payload retained in the asset source.
#[path = "svg_fonts_fc.rs"]
mod fc;

use super::{regfile, svg_sfnt};
use crate::presentation::bundled_font;
use flea::oflags::O_NOFOLLOW;
use gpui::{AssetSource, SharedString, SvgRenderer};
use std::borrow::Cow;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[cfg(test)]
pub(super) use fc::resolve_with_private_fc;

const BUNDLED_SANS: &str = "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf";
const BUNDLED_MONO: &str = "fonts/lilex/Lilex-Regular.ttf";
const MAX_FONT_BYTES: u64 = svg_sfnt::MAX_REWRITTEN_FONT_BYTES as u64;
const MAX_SCAN_ENTRIES: usize = 2048;

pub(super) struct ResolvedFallbacks {
    pub(super) sans: Vec<u8>,
    pub(super) mono: Vec<u8>,
}

struct FallbackSlots {
    resolved: bool,
    sans: Option<Vec<u8>>,
    mono: Option<Vec<u8>>,
}

pub(super) struct SystemFallbackFonts {
    slots: Mutex<FallbackSlots>,
}

impl SystemFallbackFonts {
    pub(super) fn new() -> Self {
        Self {
            slots: Mutex::new(FallbackSlots {
                resolved: false,
                sans: None,
                mono: None,
            }),
        }
    }

    #[cfg(test)]
    pub(super) fn from_fallbacks(fallbacks: ResolvedFallbacks) -> Self {
        Self {
            slots: Mutex::new(FallbackSlots {
                resolved: true,
                sans: Some(fallbacks.sans),
                mono: Some(fallbacks.mono),
            }),
        }
    }

    #[cfg(test)]
    pub(super) fn retained_bytes(&self) -> usize {
        let slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        slots.sans.as_ref().map_or(0, Vec::len) + slots.mono.as_ref().map_or(0, Vec::len)
    }
}

impl AssetSource for SystemFallbackFonts {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if path != BUNDLED_SANS && path != BUNDLED_MONO {
            return Ok(None);
        }
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if !slots.resolved {
            let fallbacks = resolve_system_fallbacks();
            slots.sans = Some(fallbacks.sans);
            slots.mono = Some(fallbacks.mono);
            slots.resolved = true;
        }
        let bytes = match path {
            BUNDLED_SANS => slots.sans.take(),
            BUNDLED_MONO => slots.mono.take(),
            _ => None,
        };
        Ok(bytes.map(Cow::Owned))
    }

    fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// Builds the preview worker's `SvgRenderer` backed by verified Latin fallback fonts.
pub(crate) fn svg_renderer() -> SvgRenderer {
    SvgRenderer::new(Arc::new(SystemFallbackFonts::new()))
}

#[cfg(test)]
pub(super) fn svg_renderer_with_fallbacks(fallbacks: ResolvedFallbacks) -> SvgRenderer {
    SvgRenderer::new(Arc::new(SystemFallbackFonts::from_fallbacks(fallbacks)))
}

pub(super) fn bundled_fallback(family: &str, postscript: &str) -> Vec<u8> {
    svg_sfnt::alias_family(bundled_font::REGULAR, 0, family, postscript)
        .unwrap_or_else(|| bundled_font::REGULAR.to_vec())
}

fn resolve_system_fallbacks() -> ResolvedFallbacks {
    let (mut sans, mut mono) = fc::resolve_via_fontconfig_default();
    if sans.is_none() || mono.is_none() {
        let files = collect_system_font_files(&[
            Path::new("/usr/share/fonts"),
            Path::new("/run/current-system/sw/share/X11/fonts"),
        ]);
        if sans.is_none() {
            sans = pick_from_scan(&files, false, "IBM Plex Sans", "IBMPlexSans-Regular");
        }
        if mono.is_none() {
            mono = pick_from_scan(&files, true, "Lilex", "Lilex-Regular");
        }
    }
    ResolvedFallbacks {
        sans: sans.unwrap_or_else(|| bundled_fallback("IBM Plex Sans", "IBMPlexSans-Regular")),
        mono: mono.unwrap_or_else(|| bundled_fallback("Lilex", "Lilex-Regular")),
    }
}

pub(super) fn is_symbol_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "symbol",
        "dingbat",
        "wingding",
        "webding",
        "d050000l",
        "fontawesome",
        "font awesome",
        "codicon",
        "octicon",
        "icomoon",
        "emoji",
        "opens___",
    ]
    .iter()
    .any(|bad| lower.contains(bad))
}

/// Opens a regular file without following a final symlink, bounds the read on the opened descriptor,
/// and validates + aliases the selected SFNT/TTC face.
pub(super) fn read_aliased_font(
    path: &Path,
    fc_index: u32,
    require_mono: bool,
    family: &str,
    postscript: &str,
) -> Option<Vec<u8>> {
    let (file, meta) = regfile::open_if_regular_with_meta(path, O_NOFOLLOW).ok()?;
    if meta.len() == 0 || meta.len() > MAX_FONT_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_FONT_BYTES) as usize);
    let read = file.take(MAX_FONT_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if read == 0 || (read as u64) > MAX_FONT_BYTES {
        return None;
    }
    svg_sfnt::alias_family_checked(&bytes, fc_index, require_mono, family, postscript)
}

fn collect_system_font_files(roots: &[&Path]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut budget = MAX_SCAN_ENTRIES;
    for root in roots {
        collect_font_files(root, 5, &mut budget, &mut files);
    }
    files
}

pub(super) fn pick_from_scan(
    files: &[PathBuf],
    mono: bool,
    family: &str,
    postscript: &str,
) -> Option<Vec<u8>> {
    let preferred: &[&str] = if mono {
        &[
            "dejavusansmono.ttf",
            "jetbrainsmono-regular.ttf",
            "liberationmono-regular.ttf",
            "notosansmono-regular.ttf",
            "notomono-regular.ttf",
        ]
    } else {
        &[
            "dejavusans.ttf",
            "notosans-regular.ttf",
            "liberationsans-regular.ttf",
            "adwaitasans-regular.ttf",
            "cantarell-regular.otf",
            "lato-regular.ttf",
            "inter-regular.ttf",
        ]
    };
    for wanted in preferred {
        if let Some(path) = files.iter().find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
        }) && let Some(bytes) = read_aliased_font(path, 0, mono, family, postscript)
        {
            return Some(bytes);
        }
    }
    for path in files {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if is_symbol_name(name) {
            continue;
        }
        if let Some(bytes) = read_aliased_font(path, 0, mono, family, postscript) {
            return Some(bytes);
        }
    }
    None
}

fn collect_font_files(dir: &Path, depth: usize, budget: &mut usize, out: &mut Vec<PathBuf>) {
    if depth == 0 || *budget == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            collect_font_files(&path, depth - 1, budget, out);
        } else if kind.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("ttf")
                        || ext.eq_ignore_ascii_case("otf")
                        || ext.eq_ignore_ascii_case("ttc")
                })
        {
            out.push(path);
        }
    }
}
