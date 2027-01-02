//! Regression tests for Quick Look SVG Latin font fallback, controlled font sets, buffer release, and safe scratch cleanup.
use super::svg_fonts::{
    bundled_fallback, pick_from_scan, read_aliased_font, resolve_with_private_fc,
    svg_renderer_with_fallbacks, ResolvedFallbacks, SystemFallbackFonts,
};
use super::svg_sfnt_tests::SyntheticFace;
use super::{decode, Mode};
use crate::presentation::bundled_font;
use gpui::{size, DevicePixels, RenderImage, SvgRenderer, SvgSize};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const MARKER: &str = ".flea-svg-test-owner";
const UNWIND_SENTINEL: &str = "flea-svg-scratch-unwind-sentinel";
const SVG_GENERIC_SANS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="360" height="80"><rect width="360" height="80" fill="#000000"/><text x="16" y="56" font-family="sans-serif" font-size="36" fill="#ffffff">Flea Vector SVG</text></svg>"##;
const SVG_OMITTED_FAMILY: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="360" height="80"><rect width="360" height="80" fill="#000000"/><text x="16" y="56" font-size="36" fill="#ffffff">Flea Vector SVG</text></svg>"##;
const SVG_ALIASED_SANS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="360" height="80"><rect width="360" height="80" fill="#000000"/><text x="16" y="56" font-family="IBM Plex Sans" font-size="36" fill="#ffffff">Flea Vector SVG</text></svg>"##;

struct ScratchDir {
    root: PathBuf,
    files: Vec<PathBuf>,
}

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        for attempt in 0..64u64 {
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let root = base.join(format!("flea-svg-{tag}-{pid}-{nanos}-{seq}-{attempt}"));
            match fs::create_dir(&root) {
                Ok(()) => {
                    let mut f = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(root.join(MARKER))
                        .expect("create ownership marker exclusively");
                    f.write_all(b"flea-svg-test\n").expect("write marker");
                    return Self {
                        root,
                        files: Vec::new(),
                    };
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("create scratch dir {}: {e}", root.display()),
            }
        }
        panic!("could not allocate exclusive scratch dir for {tag}");
    }

    fn write_new(&mut self, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        let path = self.root.join(name);
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        f.write_all(bytes)?;
        self.files.push(path.clone());
        Ok(path)
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let marker = self.root.join(MARKER);
        if !self.root.is_absolute()
            || !self.root.starts_with(std::env::temp_dir())
            || !marker.is_file()
        {
            return;
        }
        for file in self.files.drain(..) {
            let _ = fs::remove_file(file);
        }
        let _ = fs::remove_file(&marker);
        let _ = fs::remove_dir(&self.root);
    }
}

fn bright_mask(image: &RenderImage) -> Vec<bool> {
    let bytes = image.as_bytes(0).expect("rendered BGRA frame");
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2]) > 180)
        .collect()
}

fn diff_ratio(a: &[bool], b: &[bool]) -> f64 {
    let a_ink = a.iter().filter(|&&v| v).count();
    let b_ink = b.iter().filter(|&&v| v).count();
    let denom = a_ink.max(b_ink).max(1);
    a.iter().zip(b).filter(|(x, y)| x != y).count() as f64 / denom as f64
}

fn find_installed_symbol_font() -> Option<PathBuf> {
    [
        "/usr/share/fonts/opentype/urw-base35/StandardSymbolsPS.otf",
        "/usr/share/fonts/gsfonts/StandardSymbolsPS.otf",
        "/usr/share/fonts/URW/StandardSymbolsPS.otf",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
}

fn svg_with_family(family: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="360" height="80"><rect width="360" height="80" fill="#000000"/><text x="16" y="56" font-family="{family}" font-size="36" fill="#ffffff">Flea Vector SVG</text></svg>"##
    )
}

fn render_with_single_font(svg: &str, font_bytes: Vec<u8>) -> Arc<RenderImage> {
    let renderer = SvgRenderer::new(Arc::new(()));
    let parsed = renderer
        .parse_svg_with_fonts(
            svg.as_bytes(),
            [Arc::new(font_bytes) as gpui::SharedFontData],
        )
        .expect("single-font SVG parses");
    renderer
        .render_parsed(
            &parsed,
            SvgSize::ExactSize(size(DevicePixels(360), DevicePixels(80))),
        )
        .expect("single-font SVG renders")
}

fn render_untrusted_with_renderer(renderer: &SvgRenderer, svg: &str) -> Arc<RenderImage> {
    let parsed = renderer
        .parse_svg_untrusted(svg.as_bytes())
        .expect("untrusted SVG parses");
    renderer
        .render_parsed(
            &parsed,
            SvgSize::ExactSize(size(DevicePixels(360), DevicePixels(80))),
        )
        .expect("untrusted SVG renders")
}

fn assert_untrusted_latin(
    renderer: &SvgRenderer,
    label: &str,
    expected_ref: &[bool],
    sym_generic: &[bool],
    sym_omitted: &[bool],
) {
    let aliased = bright_mask(&render_untrusted_with_renderer(renderer, SVG_ALIASED_SANS));
    let ref_diff = diff_ratio(&aliased, expected_ref);
    assert!(
        ref_diff < 0.01,
        "{label}: diverged from reference ({ref_diff:.3})"
    );
    for (svg, sym_mask) in [
        (SVG_GENERIC_SANS, sym_generic),
        (SVG_OMITTED_FAMILY, sym_omitted),
    ] {
        let mask = bright_mask(&render_untrusted_with_renderer(renderer, svg));
        assert!(mask.iter().filter(|&&b| b).count() > 400);
        assert!(diff_ratio(&mask, sym_mask) > 0.25);
    }
}

#[test]
fn quick_look_svg_renders_latin_text_without_symbol_fallback() {
    let mut scratch = ScratchDir::new("default");
    let symbol_font = find_installed_symbol_font().and_then(|p| fs::read(p).ok());
    for (name, svg) in [
        ("generic-sans.svg", SVG_GENERIC_SANS),
        ("omitted-family.svg", SVG_OMITTED_FAMILY),
    ] {
        let path = scratch.write_new(name, svg.as_bytes()).expect("write SVG");
        let image = decode(&path, (360, 80), Mode::Vector, &|| true)
            .unwrap_or_else(|e| panic!("{name}: Quick Look SVG decode failed: {e:?}"));
        let mask = bright_mask(&image);
        assert!(mask.iter().filter(|&&b| b).count() > 400);
        if let Some(sym_bytes) = symbol_font.as_ref() {
            let sym_mask = bright_mask(&render_with_single_font(svg, sym_bytes.clone()));
            let ratio = diff_ratio(&mask, &sym_mask);
            assert!(
                ratio > 0.25,
                "{name}: matched Standard Symbols PS (diff {ratio:.3})"
            );
        }
    }
}

#[test]
fn controlled_font_sets_select_verified_latin_or_bundled_fallback() {
    let mut scratch = ScratchDir::new("sets");
    let real_mono_bytes = include_bytes!("../../../../tests/fonts/JetBrainsMono-Regular.ttf");
    let mut put = |name, bytes: &[u8]| scratch.write_new(name, bytes).unwrap();
    let real_mono = put("JetBrainsMono-Regular.ttf", real_mono_bytes);
    let partial = put(
        "NeutralPartial.ttf",
        &SyntheticFace::partial_without_m().build_ttf(),
    );
    let many_to_one = put(
        "NeutralFormat13.ttf",
        &SyntheticFace::many_to_one_format13().build_ttf(),
    );
    let trunc_glyf = put(
        "NeutralStubGlyf.ttf",
        &SyntheticFace::truncated_12byte_glyf().build_ttf(),
    );
    let header_cff = put(
        "NeutralHeaderCff.otf",
        &SyntheticFace::valid_latin().build_header_only_cff(false),
    );
    assert!(read_aliased_font(
        &header_cff,
        0,
        false,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_none());
    let space_dup = put(
        "NeutralSpaceDup.ttf",
        &SyntheticFace::space_collides_with_a().build_ttf(),
    );
    let sym_path = find_installed_symbol_font().unwrap_or_else(|| {
        put(
            "NeutralSymbolic.ttf",
            &SyntheticFace::symbolic_os2().build_ttf(),
        )
    });
    let sym_bytes = fs::read(&sym_path).unwrap();
    let bundled_sans = bundled_fallback("IBM Plex Sans", "IBMPlexSans-Regular");
    let bundled_mono = bundled_fallback("Lilex", "Lilex-Regular");
    // Independent references from raw un-aliased TTFs (never the rewritten bytes).
    let ref_bundled = bright_mask(&render_with_single_font(
        &svg_with_family("JetBrains Mono NL"),
        bundled_font::REGULAR.to_vec(),
    ));
    let ref_real_mono = bright_mask(&render_with_single_font(
        &svg_with_family("JetBrains Mono"),
        real_mono_bytes.to_vec(),
    ));
    let sym_generic = bright_mask(&render_with_single_font(
        SVG_GENERIC_SANS,
        sym_bytes.clone(),
    ));
    let sym_omitted = bright_mask(&render_with_single_font(SVG_OMITTED_FAMILY, sym_bytes));

    for (label, set) in [
        ("empty", vec![]),
        ("symbol-only", vec![sym_path.as_path()]),
        ("partial", vec![partial.as_path()]),
        ("many-to-one", vec![many_to_one.as_path()]),
        ("truncated-glyf", vec![trunc_glyf.as_path()]),
        ("space-collision", vec![space_dup.as_path()]),
    ] {
        let (fallbacks, used_fc_sans) = resolve_with_private_fc(&set);
        assert!(!used_fc_sans, "{label}: must reject invalid/symbol face");
        assert_eq!(fallbacks.sans, bundled_sans, "{label}: bundled sans");
        assert_eq!(fallbacks.mono, bundled_mono, "{label}: bundled mono");
        let renderer = svg_renderer_with_fallbacks(fallbacks);
        assert_untrusted_latin(&renderer, label, &ref_bundled, &sym_generic, &sym_omitted);
    }

    for (label, set) in [
        (
            "symbol-first",
            vec![sym_path.as_path(), real_mono.as_path()],
        ),
        ("mono-only", vec![real_mono.as_path()]),
    ] {
        let (fallbacks, used_fc_sans) = resolve_with_private_fc(&set);
        assert!(used_fc_sans, "{label}: real Latin font must be selected");
        let renderer = svg_renderer_with_fallbacks(fallbacks);
        assert_untrusted_latin(&renderer, label, &ref_real_mono, &sym_generic, &sym_omitted);
    }
}

#[test]
fn asset_source_releases_font_buffers_after_handing_them_to_gpui() {
    let sans = bundled_fallback("IBM Plex Sans", "IBMPlexSans-Regular");
    let mono = bundled_fallback("Lilex", "Lilex-Regular");
    let expected = sans.len() + mono.len();
    assert!(expected > 0);
    let source = Arc::new(SystemFallbackFonts::from_fallbacks(ResolvedFallbacks {
        sans,
        mono,
    }));
    assert_eq!(source.retained_bytes(), expected);

    let renderer = SvgRenderer::new(source.clone());
    let first = bright_mask(&render_untrusted_with_renderer(&renderer, SVG_ALIASED_SANS));
    assert!(first.iter().filter(|&&b| b).count() > 400);
    assert_eq!(
        source.retained_bytes(),
        0,
        "asset source must retain 0 font payload bytes after both aliases load"
    );
    assert_eq!(
        first,
        bright_mask(&render_untrusted_with_renderer(&renderer, SVG_ALIASED_SANS))
    );

    let lazy = Arc::new(SystemFallbackFonts::new());
    assert_eq!(lazy.retained_bytes(), 0);
    let lazy_renderer = SvgRenderer::new(lazy.clone());
    assert!(
        bright_mask(&render_untrusted_with_renderer(
            &lazy_renderer,
            SVG_GENERIC_SANS
        ))
        .iter()
        .filter(|&&b| b)
        .count()
            > 400
    );
    assert_eq!(lazy.retained_bytes(), 0);
}

#[test]
fn read_aliased_font_refuses_symlinks_and_empty_files() {
    let mut scratch = ScratchDir::new("regfile");
    let alias = |p: &Path| read_aliased_font(p, 0, false, "IBM Plex Sans", "IBMPlexSans-Regular");
    let target = scratch
        .write_new("latin.ttf", bundled_font::REGULAR)
        .unwrap();
    assert!(alias(&target).is_some());
    let empty = scratch.write_new("empty.ttf", b"").unwrap();
    assert!(alias(&empty).is_none());
    let link = scratch.path().join("link.ttf");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    scratch.files.push(link.clone());
    assert!(alias(&link).is_none());
}

#[test]
fn mono_fallback_rejects_proportional_latin_in_fc_and_scan_paths() {
    let mut scratch = ScratchDir::new("mono-prop");
    let proportional = scratch
        .write_new(
            "NeutralProp.ttf",
            &SyntheticFace::proportional_latin().build_ttf(),
        )
        .unwrap();
    let fixed = scratch
        .write_new(
            "NeutralFixed.ttf",
            &SyntheticFace::valid_latin().build_ttf(),
        )
        .unwrap();
    let bundled_mono = bundled_fallback("Lilex", "Lilex-Regular");
    let (fc_prop, used_fc_sans) = resolve_with_private_fc(&[proportional.as_path()]);
    assert!(used_fc_sans, "proportional Latin accepted for sans-serif");
    assert_eq!(fc_prop.mono, bundled_mono, "mono must fall back to bundled");
    let prop_only = [proportional];
    assert!(pick_from_scan(&prop_only, false, "IBM Plex Sans", "IBMPlexSans-Regular").is_some());
    assert!(pick_from_scan(&prop_only, true, "Lilex", "Lilex-Regular").is_none());
    assert!(pick_from_scan(&[fixed], true, "Lilex", "Lilex-Regular").is_some());
}

#[test]
fn scratch_dir_cleans_up_on_panic_and_never_overwrites_existing_entry() {
    // Check no-overwrite directly outside catch_unwind so any assertion failure fails immediately.
    {
        let mut scratch = ScratchDir::new("no-overwrite");
        let first = scratch.write_new("fixture.svg", b"original").unwrap();
        let err = scratch
            .write_new("fixture.svg", b"overwritten")
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&first).unwrap(), b"original");
    }

    let dir_path = Arc::new(std::sync::Mutex::new(None::<PathBuf>));
    let capture = dir_path.clone();
    let payload = std::panic::catch_unwind(move || {
        let mut scratch = ScratchDir::new("unwind");
        *capture.lock().unwrap() = Some(scratch.path().to_path_buf());
        let _ = scratch.write_new("fixture.svg", b"original").unwrap();
        panic!("{UNWIND_SENTINEL}");
    })
    .expect_err("expected intentional unwind");
    let msg = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str));
    assert_eq!(msg, Some(UNWIND_SENTINEL));
    let cleaned = dir_path.lock().unwrap().clone().expect("recorded path");
    assert!(!cleaned.exists(), "ScratchDir leaked {}", cleaned.display());
}
