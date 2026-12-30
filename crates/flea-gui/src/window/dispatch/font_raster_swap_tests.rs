use super::*;
use gpui::{px, size, Bounds, Pixels, Point};

fn srgb(color: &str) -> [u8; 3] {
    contrast::parse(color)
        .unwrap()
        .map(|component| (component * 255.).round() as u8)
}

fn send_opaque_sheet(mounted: &mut MountedFont, path: &str) {
    let (id, ink, ground) = mounted.cx.read(|cx| {
        let font = mounted.font.read(cx);
        (
            font.page.pending,
            srgb(&font.theme.foreground),
            srgb(&font.theme.surface),
        )
    });
    assert_ne!(id, 0);
    image::RgbaImage::from_fn(96, 18, |x, y| {
        let coverage = match (x % 12, y) {
            (2, 2..=15) => 128,
            (3..=5, 2..=15) | (6..=9, 8..=10) => 255,
            _ => 0,
        };
        let [r, g, b] = std::array::from_fn(|i| {
            ((u32::from(ink[i]) * coverage + u32::from(ground[i]) * (255 - coverage) + 127) / 255)
                as u8
        });
        image::Rgba([r, g, b, 255])
    })
    .save(path)
    .unwrap();
    assert!(route(
        &mounted.shell,
        &mut mounted.cx,
        &font_reply(id, &[path; SAMPLE_SIZES.len()]),
    ));
    draw(&mut mounted.cx);
    assert_eq!(mounted.cx.read(|cx| mounted.font.read(cx).page.pending), 0);
}

fn painted(mounted: &MountedFont) -> std::sync::Arc<gpui::RenderImage> {
    mounted.cx.read(|cx| {
        let view = mounted.font.read(cx);
        assert!(view.drawn());
        view.painted_last
            .borrow()
            .clone()
            .expect("sample was painted")
    })
}

fn check_opaque_switch(cx: &mut TestAppContext, column: bool) {
    let mut mounted = open_font(cx, column, desktop(false), 12, 14);
    let fixture = InkedSheet::new();
    let path = fixture.path();
    send_opaque_sheet(&mut mounted, &path);
    let mut failures = Vec::new();
    for (theme, direction) in [
        (desktop(true), "dark to light"),
        (desktop(false), "light to dark"),
    ] {
        let before = painted(&mounted);
        assert!(before
            .as_bytes(0)
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[3] == 255));
        mounted.cx.update(|window, cx| {
            cx.set_global(theme);
            mounted
                .shell
                .update(cx, |shell, cx| shell.restyle_frames(window, cx));
        });
        draw(&mut mounted.cx);
        let (id, ground) = mounted.cx.read(|cx| {
            let view = mounted.font.read(cx);
            (view.page.pending, view.theme.surface.clone())
        });
        assert_ne!(id, 0, "withhold the new palette's reply");
        let current = painted(&mounted);
        let data = current.as_bytes(0).unwrap();
        let at = |x, y| data.as_chunks::<4>().0[y * 96 + x];
        let [b, g, r, stroke] = at(4_usize, 4_usize);
        let ground_alpha = at(0, 0)[3];
        let edge = at(2, 4)[3];
        let ink = format!("#{r:02x}{g:02x}{b:02x}");
        let ratio = contrast::ratio(&ink, &ground);
        if ground_alpha != 0 || !(125..=131).contains(&edge) || stroke != 255 || ratio < 4.55 {
            failures.push(format!(
                "{direction}: background alpha {ground_alpha}, edge {edge}, stroke {stroke}, contrast {ratio}"
            ));
        }
        send_opaque_sheet(&mut mounted, &path);
        assert_ne!(painted(&mounted).id, current.id);
    }
    close(&mounted.shell, &mut mounted.cx);
    assert!(failures.is_empty(), "{failures:?}");
}

#[gpui::test]
fn font_r3_quick_look_retints_opaque_fallback(cx: &mut TestAppContext) {
    check_opaque_switch(cx, false);
}

#[gpui::test]
fn font_r3_columns_retints_opaque_fallback(cx: &mut TestAppContext) {
    check_opaque_switch(cx, true);
}

struct RasterSheet {
    paths: Vec<std::path::PathBuf>,
    // Ink offsets in device pixels: display top, brace top, uppercase right.
    ink: [f32; 3],
    extents: [f32; 3],
}

fn raster_sheet(
    root: &std::path::Path,
    column: bool,
    scale: u32,
    request_has_scale: bool,
) -> RasterSheet {
    let out = root.join(scale.to_string());
    std::fs::create_dir(&out).unwrap();
    let paths: Vec<_> = (0..INKED_SHEET_FILES)
        .map(|i| out.join(format!("{i}.png")))
        .collect();
    let (sizes, ink) = if let Ok(backend) = std::env::var("FLEA_FONT_SWAP_TEST_BIN") {
        let font = root.join("JetBrainsMono-Regular.ttf");
        std::fs::write(
            &font,
            include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf"),
        )
        .unwrap();
        for path in &paths {
            std::fs::File::create_new(path).unwrap();
        }
        let mut worker = std::process::Command::new(backend);
        worker
            .arg("--font-specimen-worker")
            .arg(&font)
            .arg(&out)
            .args([
                "sheet",
                if column { "column" } else { "look" },
                "#c0caf5",
                &format!("{},{},{}", 22 * scale, 15 * scale, 12 * scale),
                "#f7768e,#ff9e64,#e0af68,#9ece6a,#7aa2f7,#bb9af7",
                flea::ui_logic_doc_preview::font::SAMPLE_TEXT,
            ]);
        if request_has_scale {
            worker.arg(format!("scale={scale}"));
        }
        assert!(worker.status().unwrap().success());
        let rows: Vec<_> = paths
            .iter()
            .map(|path| image::open(path).unwrap().into_rgba8())
            .collect();
        let display = rows[0]
            .enumerate_pixels()
            .find(|(_, _, p)| p[3] >= 16)
            .unwrap()
            .1;
        let caps = rows[1]
            .enumerate_pixels()
            .filter(|(_, _, p)| p[3] >= 16)
            .map(|(x, _, _)| x)
            .max()
            .unwrap();
        let code = &rows[SPECIMEN_LINES];
        let brace = code
            .enumerate_pixels()
            .find(|(_, y, p)| *y >= code.height() * 2 / 3 && p[3] >= 16)
            .unwrap()
            .1;
        (
            std::array::from_fn(|i| rows[i].dimensions()),
            [display, brace, caps],
        )
    } else {
        let (sizes, ink) = jetbrains_raster_dimensions(column, scale);
        for (path, (w, h)) in paths.iter().zip(sizes) {
            image::RgbaImage::from_pixel(w, h, image::Rgba([144, 144, 144, 255]))
                .save(path)
                .unwrap();
        }
        (sizes, ink)
    };
    RasterSheet {
        paths,
        ink: ink.map(|p| p as f32),
        extents: [
            sizes[0].1 as f32,
            sizes[SPECIMEN_LINES].1 as f32,
            sizes[1].0 as f32,
        ],
    }
}

// Exact PNG dimensions and ink offsets recorded from the native JetBrains Mono worker.
fn jetbrains_raster_dimensions(
    column: bool,
    scale: u32,
) -> ([(u32, u32); INKED_SHEET_FILES], [u32; 3]) {
    match (column, scale) {
        (false, 1) => (
            [
                (200, 52),
                (283, 27),
                (283, 27),
                (479, 23),
                (570, 32),
                (389, 23),
                (312, 19),
                (206, 63),
            ],
            [1, 44, 280],
        ),
        (false, 2) => (
            [
                (398, 102),
                (564, 52),
                (564, 52),
                (956, 44),
                (1138, 62),
                (776, 44),
                (622, 36),
                (410, 126),
            ],
            [2, 89, 559],
        ),
        (true, 1) => (
            [
                (137, 36),
                (190, 19),
                (190, 19),
                (183, 19),
                (227, 23),
                (155, 23),
                (1, 1),
                (206, 63),
            ],
            [1, 44, 187],
        ),
        (true, 2) => (
            [
                (272, 70),
                (378, 36),
                (378, 36),
                (364, 36),
                (452, 44),
                (308, 44),
                (1, 1),
                (410, 126),
            ],
            [1, 89, 373],
        ),
        _ => unreachable!("JetBrains Mono fixtures cover 1x and 2x"),
    }
}

fn send_raster(mounted: &mut MountedFont, raster: &RasterSheet) {
    let id = mounted.cx.read(|cx| mounted.font.read(cx).page.pending);
    assert_ne!(id, 0);
    let paths: Vec<_> = raster
        .paths
        .iter()
        .map(|path| path.to_str().unwrap())
        .collect();
    assert!(route(
        &mounted.shell,
        &mut mounted.cx,
        &font_reply(id, &paths)
    ));
    draw(&mut mounted.cx);
    assert_eq!(mounted.cx.read(|cx| mounted.font.read(cx).page.pending), 0);
}

fn placed(mounted: &MountedFont) -> (Vec<Option<Bounds<Pixels>>>, Point<Pixels>) {
    mounted.cx.read(|cx| {
        let font = mounted.font.read(cx);
        assert!(font.drawn());
        let (rows, caption) = font.sample_bounds();
        (rows.to_vec(), caption)
    })
}

fn anchors(mounted: &MountedFont, raster: &RasterSheet) -> [f32; 4] {
    let (rows, caption) = placed(mounted);
    let display = rows[0].unwrap();
    let code = rows[SPECIMEN_LINES].unwrap();
    let caps = rows[1].unwrap();
    let coordinate = |i: usize, origin: Pixels, span: Pixels| {
        f32::from(origin) + raster.ink[i] * f32::from(span) / raster.extents[i]
    };
    [
        caption.y.into(),
        coordinate(0, display.top(), display.size.height),
        coordinate(1, code.top(), code.size.height),
        coordinate(2, caps.left(), caps.size.width),
    ]
}

fn groups_at(mounted: &mut MountedFont, height: u32) -> Vec<bool> {
    mounted
        .cx
        .simulate_resize(size(px(1280.), px(height as f32)));
    draw(&mut mounted.cx);
    placed(mounted).0.iter().map(Option::is_some).collect()
}

fn check_real_scale_swap(cx: &mut TestAppContext, column: bool, from: u32, to: u32) {
    let mut mounted = open_font(cx, column, stock("tokyo-night"), 12, 14);
    let root = crate::dirwake::tests::scratch("font-real-scale");
    let request_has_scale = mounted.request.get("rasterScale").is_some();
    let original = raster_sheet(root.path(), column, from, request_has_scale);
    let replacement = raster_sheet(root.path(), column, to, request_has_scale);
    mounted.cx.simulate_resize(size(px(1280.), px(800.)));
    mounted.cx.simulate_scale_factor_change(from as f32);
    draw(&mut mounted.cx);
    send_raster(&mut mounted, &original);
    let before = anchors(&mounted, &original);

    // Find the first height that fits code with the original raster and check both sides.
    let (mut low, mut high) = (250, 800);
    assert!(!groups_at(&mut mounted, low)[SPECIMEN_LINES]);
    while high - low > 1 {
        let middle = (high + low) / 2;
        if groups_at(&mut mounted, middle)[SPECIMEN_LINES] {
            high = middle;
        } else {
            low = middle;
        }
    }
    let groups = |mounted: &mut MountedFont| [groups_at(mounted, low), groups_at(mounted, high)];
    let before_groups = groups(&mut mounted);
    assert!(!before_groups[0][SPECIMEN_LINES] && before_groups[1][SPECIMEN_LINES]);
    groups_at(&mut mounted, 800);

    mounted.cx.simulate_scale_factor_change(to as f32);
    draw(&mut mounted.cx);
    assert_ne!(mounted.cx.read(|cx| mounted.font.read(cx).page.pending), 0);
    let waiting = anchors(&mounted, &original);
    let waiting_groups = groups(&mut mounted);
    groups_at(&mut mounted, 800);

    send_raster(&mut mounted, &replacement);
    let landed = anchors(&mounted, &replacement);
    let landed_groups = groups(&mut mounted);
    close(&mounted.shell, &mut mounted.cx);
    let mut failures = Vec::new();
    for (stage, actual, actual_groups) in [
        ("pending", waiting, waiting_groups),
        ("settled", landed, landed_groups),
    ] {
        let changes = std::array::from_fn::<_, 4, _>(|i| actual[i] - before[i]);
        if !changes.iter().all(|change| change.abs() <= 1.) {
            failures.push(format!(
                "{stage}: caption, display, brace and uppercase deltas {changes:?}"
            ));
        }
        if actual_groups != before_groups {
            failures.push(format!("{stage}: groups at heights {low} and {high} changed from {before_groups:?} to {actual_groups:?}"));
        }
    }
    assert!(failures.is_empty(), "{from}x to {to}x: {failures:?}");
}

#[gpui::test]
fn font_r4_real_quick_look_1x_to_2x(cx: &mut TestAppContext) {
    check_real_scale_swap(cx, false, 1, 2);
}

#[gpui::test]
fn font_r4_real_quick_look_2x_to_1x(cx: &mut TestAppContext) {
    check_real_scale_swap(cx, false, 2, 1);
}

#[gpui::test]
fn font_r4_real_columns_1x_to_2x(cx: &mut TestAppContext) {
    check_real_scale_swap(cx, true, 1, 2);
}

#[gpui::test]
fn font_r4_real_columns_2x_to_1x(cx: &mut TestAppContext) {
    check_real_scale_swap(cx, true, 2, 1);
}
