use super::{Rows, DROP, HEIGHT, HOVERED, LIFTED, MARKED, PLAIN, WIDTH};
use crate::{
    list::{bench::real_cx, hover_wash::HoverWash, HOVER, TRACK},
    palette::{color, Theme},
    window::{
        glass::{self, Inputs},
        glass_tests::contrast_controls::{self, FRAME_CONTRAST, STOCK_PALETTE_COUNT},
        startup::View,
    },
};
use flea::theme::{ratio, Color, Material, Theme as Core, ThemeColors};
use gpui::{px, size, AppContext, Hsla, WindowBackgroundAppearance};
use std::{cell::RefCell, collections::BTreeMap};

thread_local! {
    static CHEVRONS: RefCell<Option<BTreeMap<usize, Hsla>>> = const { RefCell::new(None) };
}

pub(crate) fn record_chevron(index: usize, ink: Hsla) {
    CHEVRONS.with_borrow_mut(|capture| {
        if let Some(chevrons) = capture {
            chevrons.insert(index, ink);
        }
    });
}

fn wash(parts: &ThemeColors, view: View, index: usize, grey: bool) -> Color {
    let [accent, cursor, marked] = contrast_controls::row_washes(parts);
    match index {
        0 if grey => cursor,
        0 | DROP => accent,
        MARKED if view == View::Grid && grey => parts.foreground.alpha(f64::from(TRACK)),
        MARKED => marked,
        HOVERED => parts.foreground.alpha(f64::from(HOVER)),
        LIFTED if view == View::Columns => parts.foreground.alpha(f64::from(HOVER)),
        LIFTED | PLAIN => parts.foreground.alpha(0.),
        _ => panic!("unexpected row {index}"),
    }
}

fn opaque_icon(theme: Theme, view: View, index: usize) -> Hsla {
    match (view, index) {
        (View::List, 0 | MARKED | DROP | HOVERED)
        | (View::Columns, 0 | DROP)
        | (View::Grid, 0 | MARKED) => theme.foreground,
        (View::List, _) => theme.metadata_frame,
        _ => theme.muted_frame,
    }
}

fn worst(parts: &ThemeColors, glass: Inputs, wash: Color, ink: Hsla) -> f64 {
    let alpha = f64::from(glass.wanted_list_alpha) / 255.;
    let backdrops = Material::from_colors(parts, true).backdrops();
    let ink = color(ink).quantized();
    let mut worst = f64::INFINITY;
    for plane in [parts.background, parts.surface] {
        for backdrop in backdrops {
            let floor = plane.alpha(alpha).over(backdrop);
            for ground in [wash.over(floor), wash.over(floor.quantized()).quantized()] {
                worst = worst.min(ratio(ink.over(ground).quantized(), ground));
            }
        }
    }
    worst
}

#[test]
fn glass_p2_row_icons_and_chevrons() {
    use WindowBackgroundAppearance::{Opaque, Transparent};

    let stock = contrast_controls::palettes();
    let themes = stock
        .get("palettes")
        .and_then(|set| set.as_object())
        .expect("stock palettes");
    assert_eq!(themes.len(), STOCK_PALETTE_COUNT);
    let mut cx = real_cx();
    cx.update(|cx| cx.set_global(HoverWash(true)));
    let mut failures = Vec::new();
    let mut minimum = f64::INFINITY;

    for view in [View::List, View::Columns, View::Grid] {
        let handle = cx.open_window(size(px(WIDTH), px(HEIGHT)), |_, _| Rows::new(view));
        for (name, text) in themes {
            let text = text.as_str().expect("palette text");
            let parts = Core::resolve(text, "", "", None, "monospace").colors;
            let theme = Theme {
                glass: Inputs::resolve(text, "", "", false, true),
                ..Theme::from_text(text)
            };
            cx.update(|cx| cx.set_global(theme));
            for (appearance, grey) in [(Opaque, false), (Transparent, false), (Transparent, true)] {
                handle
                    .update(&mut cx, |root, _, _| root.grey = grey)
                    .expect("row paint window");
                let chevrons = cx
                    .update_window(handle.into(), |_, window, cx| {
                        glass::mount(window, appearance, cx);
                        CHEVRONS.replace(Some(BTreeMap::new()));
                        window.refresh();
                        window.draw(cx).clear(cx);
                        CHEVRONS.take().expect("chevron capture was armed")
                    })
                    .expect("row paint window");
                let icons = handle
                    .read_with(&cx, |root, _| {
                        let capture =
                            |marks: &RefCell<Vec<crate::row::language_capture::Painted>>| {
                                marks
                                    .borrow()
                                    .iter()
                                    .map(|mark| (mark.index, mark.ink))
                                    .collect::<BTreeMap<_, _>>()
                            };
                        match view {
                            View::List => capture(&root.list.borrow().language_paint),
                            View::Columns => capture(&root.track.borrow().language_paint),
                            View::Grid => capture(&root.grid.borrow().language_paint),
                            _ => unreachable!(),
                        }
                    })
                    .expect("row paint window");
                assert_eq!(
                    icons.keys().copied().collect::<Vec<_>>(),
                    [0, MARKED, DROP, HOVERED, LIFTED, PLAIN],
                    "{name} {view:?}"
                );
                assert_eq!(
                    chevrons.keys().copied().collect::<Vec<_>>(),
                    if view == View::Columns {
                        vec![0, DROP, LIFTED]
                    } else {
                        vec![]
                    },
                    "{name} {view:?}"
                );

                for (kind, painted) in [("icon", icons), ("chevron", chevrons)] {
                    for (index, ink) in painted {
                        if appearance == Opaque {
                            assert_eq!(
                                ink,
                                opaque_icon(theme, view, index),
                                "{name} {view:?} {kind} row {index}"
                            );
                            continue;
                        }
                        let row_wash = wash(&parts, view, index, grey);
                        let contrast = worst(&parts, theme.glass, row_wash, ink);
                        minimum = minimum.min(contrast);
                        let primary = theme.glass.chrome_inks.expect("automatic glass inks")[0];
                        let primary_contrast = worst(&parts, theme.glass, row_wash, primary);
                        if contrast < FRAME_CONTRAST || contrast >= primary_contrast {
                            failures.push(format!(
                                "{name} {view:?} {kind} row {index} grey={grey}: {contrast:.4}:1 (primary {primary_contrast:.4}:1)"
                            ));
                        }
                    }
                }
            }
        }
        handle
            .update(&mut cx, |_, window, _| window.remove_window())
            .expect("row paint window");
    }
    println!("GLASS_P2 lowest row icon and chevron contrast: {minimum:.6}:1");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
