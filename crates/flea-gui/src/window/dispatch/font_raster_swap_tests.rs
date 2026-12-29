use super::*;
use gpui::{px, size, Bounds, Pixels, Point};

fn srgb(color: &str) -> [u8; 3] {
    contrast::parse(color)
        .unwrap()
        .map(|component| (component * 255.).round() as u8)
}

fn send_opaque_sheet(mounted: &mut MountedFont<'_>, path: &str) {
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
        mounted.cx,
        &font_reply(id, &[path; SAMPLE_SIZES.len()]),
    ));
    draw(mounted.cx);
    assert_eq!(mounted.cx.read(|cx| mounted.font.read(cx).page.pending), 0);
}

fn painted(mounted: &MountedFont<'_>) -> std::sync::Arc<gpui::RenderImage> {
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
        draw(mounted.cx);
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
    close(&mounted.shell, mounted.cx);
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

const SHEET: [(u32, u32); INKED_SHEET_FILES] = [
    (130, 54),
    (170, 42),
    (178, 42),
    (179, 42),
    (140, 25),
    (140, 25),
    (140, 25),
    (165, 34),
];

fn send_scale_sheet(mounted: &mut MountedFont<'_>, scale: u32, tall: bool) {
    let id = mounted.cx.read(|cx| mounted.font.read(cx).page.pending);
    assert_ne!(id, 0);
    let fixture = crate::dirwake::tests::scratch("font-scale");
    let files = SHEET
        .into_iter()
        .enumerate()
        .map(|(index, (w, h))| {
            let path = fixture.path().join(format!("{index}.png"));
            let h = h * scale * if tall { 3 } else { 1 };
            image::RgbaImage::from_pixel(w * scale, h, image::Rgba([144, 144, 144, 255]))
                .save(&path)
                .unwrap();
            path
        })
        .collect::<Vec<_>>();
    let paths = files
        .iter()
        .map(|path| path.to_str().unwrap())
        .collect::<Vec<_>>();
    assert!(route(&mounted.shell, mounted.cx, &font_reply(id, &paths)));
    draw(mounted.cx);
    assert_eq!(mounted.cx.read(|cx| mounted.font.read(cx).page.pending), 0);
}

fn placed(mounted: &MountedFont<'_>) -> (Vec<Option<Bounds<Pixels>>>, Point<Pixels>) {
    mounted.cx.read(|cx| {
        let font = mounted.font.read(cx);
        assert!(font.drawn());
        let (rows, caption) = font.sample_bounds();
        (rows.to_vec(), caption)
    })
}

fn check_scale_swap(cx: &mut TestAppContext, column: bool, from: u32, to: u32) {
    for tall in [false, true] {
        let mut mounted = open_font(cx, column, desktop(false), 12, 14);
        mounted.cx.simulate_resize(size(px(1280.), px(800.)));
        mounted.cx.simulate_scale_factor_change(from as f32);
        draw(mounted.cx);
        send_scale_sheet(&mut mounted, from, tall);
        let (rows, caption) = placed(&mounted);
        assert!(rows[0].is_some(), "the display row fits");
        assert_eq!(
            rows[SPECIMEN_LINES].is_some(),
            !tall,
            "exercise both row sets"
        );
        mounted.cx.simulate_scale_factor_change(to as f32);
        draw(mounted.cx);
        assert_ne!(mounted.cx.read(|cx| mounted.font.read(cx).page.pending), 0);
        let waiting = placed(&mounted);
        send_scale_sheet(&mut mounted, to, tall);
        let landed = placed(&mounted);
        close(&mounted.shell, mounted.cx);
        let near = |a: Pixels, b: Pixels| f32::from(a - b).abs() <= 1.;
        for (stage, (actual_rows, actual_caption)) in [("pending", waiting), ("settled", landed)] {
            assert!(
                near(actual_caption.x, caption.x) && near(actual_caption.y, caption.y),
                "{from}x to {to}x, {stage}: caption {caption:?} moved to {actual_caption:?}",
            );
            for (index, (before, actual)) in rows.iter().zip(actual_rows).enumerate() {
                match (before, actual) {
                    (Some(before), Some(actual)) => assert!(
                        before.size == actual.size && near(before.left(), actual.left()) && near(before.top(), actual.top()),
                        "{from}x to {to}x, {stage}: row {index} moved from {before:?} to {actual:?}",
                    ),
                    (None, None) => (),
                    _ => panic!("{from}x to {to}x, {stage}: row {index} changed visibility"),
                }
            }
        }
    }
}

#[gpui::test]
fn font_r3_quick_look_retains_1x_sheet_at_2x(cx: &mut TestAppContext) {
    check_scale_swap(cx, false, 1, 2);
}

#[gpui::test]
fn font_r3_quick_look_retains_2x_sheet_at_1x(cx: &mut TestAppContext) {
    check_scale_swap(cx, false, 2, 1);
}

#[gpui::test]
fn font_r3_columns_retains_1x_sheet_at_2x(cx: &mut TestAppContext) {
    check_scale_swap(cx, true, 1, 2);
}

#[gpui::test]
fn font_r3_columns_retains_2x_sheet_at_1x(cx: &mut TestAppContext) {
    check_scale_swap(cx, true, 2, 1);
}
