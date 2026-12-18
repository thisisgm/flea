use super::{Rows, COPIED, CUT, DROP, HEIGHT, HOVERED, LIFTED, MARKED, PLAIN, WIDTH};
use crate::{
    g2::file_clipboard::marks::{GridMarks, ViewMarks},
    list::{bench::real_cx, hover_wash::HoverWash, HOVER},
    palette::{color, Theme},
    row::{language_capture::Painted, marks::ClipMark},
    window::{
        glass::{self, Inputs},
        glass_tests::contrast_controls::{self, FRAME_CONTRAST, STOCK_PALETTE_COUNT},
        startup::View,
    },
};
use flea::theme::{ratio, Color, Material, Theme as Core, ThemeColors};
use gpui::{px, size, AppContext, Hsla, WindowBackgroundAppearance};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

#[derive(Default)]
struct Marks {
    chevrons: BTreeMap<usize, Hsla>,
    clipboard: Vec<(usize, String, Hsla)>,
}

thread_local! {
    static MARKS: RefCell<Option<Marks>> = const { RefCell::new(None) };
}

pub(crate) fn record_chevron(index: usize, ink: Hsla) {
    MARKS.with_borrow_mut(|capture| {
        if let Some(marks) = capture {
            marks.chevrons.insert(index, ink);
        }
    });
}

pub(crate) fn record_clipboard_mark(index: usize, key: &str, ink: Hsla) {
    MARKS.with_borrow_mut(|capture| {
        if let Some(marks) = capture {
            marks.clipboard.push((index, key.into(), ink));
        }
    });
}

impl Rows {
    fn with_clipboard(mut self, index: usize, mark: ClipMark) -> Self {
        let row = self.held.row(index).expect("clipboard fixture row");
        let clip = flea::ui_logic_file_clipboard::Clip {
            paths: vec![format!("/files/{}", row.name)],
            moving: mark == ClipMark::Cut,
            ..Default::default()
        };
        let mut list = self.list.borrow_mut();
        list.view.clip.scope("/files");
        list.view.clip.set(&clip.paths, clip.moving);
        drop(list);
        self.clipboard = Some(Rc::new(GridMarks {
            marks: Rc::new(ViewMarks::new(1, &clip)),
            base: "/files".into(),
        }));
        self
    }
}

fn wash(parts: &ThemeColors, view: View, index: usize, grey: bool) -> Color {
    let [accent, cursor, marked] = contrast_controls::row_washes(parts);
    match index {
        0 if grey => cursor,
        0 | DROP => accent,
        MARKED => marked,
        HOVERED => parts.foreground.alpha(f64::from(HOVER)),
        LIFTED if view == View::Columns => parts.foreground.alpha(f64::from(HOVER)),
        LIFTED | PLAIN | CUT | COPIED => parts.foreground.alpha(0.),
        _ => panic!("unexpected row {index}"),
    }
}

fn opaque_icon(theme: Theme, view: View, index: usize) -> Hsla {
    match (view, index) {
        (View::List, 0 | DROP | HOVERED) | (View::Columns, 0 | DROP) | (View::Grid, 0) => {
            theme.foreground
        }
        (View::List, _) => theme.metadata_frame,
        _ => theme.muted_frame,
    }
}

fn grounds(parts: &ThemeColors, glass: Inputs, wash: Color) -> impl Iterator<Item = Color> + use<> {
    let alpha = f64::from(glass.wanted_list_alpha) / 255.;
    let backdrops = Material::from_colors(parts, true).backdrops();
    [parts.background, parts.surface]
        .into_iter()
        .flat_map(move |plane| {
            backdrops.into_iter().flat_map(move |backdrop| {
                let floor = plane.alpha(alpha).over(backdrop);
                [wash.over(floor), wash.over(floor.quantized()).quantized()]
            })
        })
}

const ROLE_CONTRAST_TARGET: f64 = 3.15;

fn contrast(ink: Hsla, ground: Color) -> f64 {
    ratio(color(ink).quantized().over(ground).quantized(), ground)
}

fn worst(parts: &ThemeColors, glass: Inputs, wash: Color, ink: Hsla) -> f64 {
    grounds(parts, glass, wash)
        .map(|ground| contrast(ink, ground))
        .fold(f64::INFINITY, f64::min)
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
    let mut clipboard_minimum = f64::INFINITY;
    let mut full_dim_checks = 0;
    let views = [View::List, View::Columns, View::Grid];
    for (view, (index, mark)) in views
        .into_iter()
        .flat_map(|view| [(CUT, ClipMark::Cut), (COPIED, ClipMark::Copy)].map(|mark| (view, mark)))
    {
        let handle = cx.open_window(size(px(WIDTH), px(HEIGHT)), |_, _| {
            Rows::new(view).with_clipboard(index, mark)
        });
        for (name, text) in themes {
            let text = text.as_str().expect("palette text");
            let parts = Core::resolve(text, "", "", None, "monospace").colors;
            let theme = Theme {
                glass: Inputs::resolve(text, "", "", false, true),
                ..Theme::from_text(text)
            };
            cx.update(|cx| cx.set_global(theme));
            for (appearance, grey) in [
                (Opaque, false),
                (Opaque, true),
                (Transparent, false),
                (Transparent, true),
            ] {
                handle
                    .update(&mut cx, |root, _, _| root.grey = grey)
                    .expect("row paint window");
                let (marks, selection, plane) = cx
                    .update_window(handle.into(), |_, window, cx| {
                        glass::mount(window, appearance, cx);
                        MARKS.replace(Some(Marks::default()));
                        window.refresh();
                        window.draw(cx).clear(cx);
                        use glass::producers::{self, Producer};
                        let plane =
                            producers::color(Producer::Listing, theme.background, window, cx);
                        let selection =
                            crate::palette::Selection::new(theme.foreground, theme.accent)
                                .themed(&theme, theme.foreground)
                                .for_window(theme.background, window, cx);
                        (
                            MARKS.take().expect("row mark capture was armed"),
                            selection,
                            plane,
                        )
                    })
                    .expect("row paint window");
                let icons = handle
                    .read_with(&cx, |root, _| match view {
                        View::List => captured_inks(root.list.borrow().language_marks()),
                        View::Columns => root
                            .track
                            .borrow()
                            .language_paint
                            .borrow()
                            .iter()
                            .map(|mark| (mark.index, mark.ink))
                            .collect(),
                        View::Grid => captured_inks(root.grid.borrow().language_marks()),
                        _ => unreachable!(),
                    })
                    .expect("row paint window");
                assert_eq!(
                    icons.keys().copied().collect::<Vec<_>>(),
                    [0, MARKED, DROP, HOVERED, LIFTED, PLAIN, CUT, COPIED],
                    "{name} {view:?}"
                );
                assert_eq!(
                    marks.chevrons.keys().copied().collect::<Vec<_>>(),
                    if view == View::Columns {
                        vec![0, DROP, LIFTED]
                    } else {
                        vec![]
                    },
                    "{name} {view:?}"
                );

                let glass_inks = theme.glass.chrome_inks.expect("automatic glass inks");
                let expected_ink = if appearance == Opaque {
                    theme.muted_frame
                } else {
                    // The muted frame is slot 5 of the glass chrome recipe.
                    glass_inks[5]
                };
                let context = format!("{name} {view:?} {appearance:?} {mark:?} grey={grey}");
                assert_eq!(
                    marks.clipboard,
                    [(index, mark.svg().0.to_string(), expected_ink)],
                    "{context} clipboard mark ink"
                );
                if mark == ClipMark::Copy {
                    assert_eq!(icons[&index], icons[&PLAIN], "{context} file icon");
                } else {
                    let alpha = icons[&index].a;
                    assert!(alpha >= crate::list::CUT_DIM, "{context} cut alpha {alpha}");
                }
                if appearance == Transparent {
                    for ground in grounds(&parts, theme.glass, wash(&parts, view, index, grey)) {
                        let ink = contrast(marks.clipboard[0].2, ground);
                        let primary = contrast(glass_inks[0], ground);
                        clipboard_minimum = clipboard_minimum.min(ink);
                        assert!(
                            ink >= FRAME_CONTRAST && ink < primary,
                            "{context} clipboard mark contrast {ink:.6}:1 (primary {primary:.6}:1)"
                        );
                    }
                }

                for (kind, painted) in [("icon", icons), ("chevron", marks.chevrons)] {
                    for (index, ink) in painted {
                        if index == MARKED {
                            assert_eq!(ink, selection.icon, "{context} selected {kind}");
                            for backdrop in crate::palette::BACKDROP_LIMITS {
                                let ground = color(selection.fill)
                                    .over(color(plane).over(backdrop).quantized())
                                    .quantized();
                                let measured = contrast(ink, ground);
                                assert!(
                                    measured >= FRAME_CONTRAST,
                                    "{context} selected {kind}: {measured}"
                                );
                                minimum = minimum.min(measured);
                            }
                            continue;
                        }
                        let row_wash = wash(&parts, view, index, grey);
                        if appearance == Opaque {
                            let ground = row_wash.over(color(plane)).quantized();
                            let measured = contrast(ink, ground);
                            assert!(
                                measured >= FRAME_CONTRAST,
                                "{context} {kind} row {index}: {measured}"
                            );
                            minimum = minimum.min(measured);
                            let role = if kind == "chevron" {
                                theme.foreground
                            } else {
                                opaque_icon(theme, view, index)
                            };
                            let cut = index == CUT && mark == ClipMark::Cut;
                            if cut {
                                let dimmed = Hsla {
                                    a: crate::list::CUT_DIM,
                                    ..ink
                                };
                                if contrast(dimmed, ground) >= ROLE_CONTRAST_TARGET {
                                    assert_eq!(ink.a, dimmed.a, "{context} cut alpha");
                                    full_dim_checks += 1;
                                }
                            } else if contrast(role, ground) >= ROLE_CONTRAST_TARGET {
                                assert_eq!(ink, role, "{context} {kind} row {index}");
                            }
                            continue;
                        }
                        let contrast = worst(&parts, theme.glass, row_wash, ink);
                        minimum = minimum.min(contrast);
                        let primary_contrast = worst(&parts, theme.glass, row_wash, glass_inks[0]);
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
    println!("GLASS_P2 lowest clipboard mark contrast: {clipboard_minimum:.6}:1");
    assert!(
        full_dim_checks > 0,
        "the stock fixtures exercise minimum cut opacity"
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn captured_inks(marks: impl Iterator<Item = Painted>) -> BTreeMap<usize, Hsla> {
    marks.map(|mark| (mark.index, mark.ink)).collect()
}
