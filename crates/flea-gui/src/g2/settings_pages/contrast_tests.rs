//! Exercise the real heading styles in both writing directions.
use super::{geometry_tests::settings_in, Ink, SettingsView};
use crate::palette::{color, Theme};
use flea::theme::ratio;
use gpui::{AppContext, Styled, TestAppContext};

fn themes() -> [Theme; 2] {
    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap();
    ["tokyo-night", "catppuccin-latte"]
        .map(|name| Theme::from_text(palettes.get(name).unwrap().as_str().unwrap()))
}

#[gpui::test]
fn matched_headings_clear_both_grounds_on_search_and_reopen(cx: &mut TestAppContext) {
    for language in ["en", "ar"] {
        let view = cx.new(|cx| SettingsView::new(settings_in(language), cx));
        view.update(cx, |view, _| {
            assert_eq!(view.heading_spacing() == 0., language == "ar");
            let label = view.panel.catalog.tr("dialogs.output.layout");
            for theme in themes() {
                let ink = Ink::inherited(&Default::default(), theme);
                let surface = color(ink.surface).quantized();
                let wash = color(ink.wash14).over(surface).quantized();
                for _ in 0..2 {
                    view.panel.query_changed(label.clone());
                    let group = view
                        .panel
                        .results
                        .iter()
                        .find(|group| {
                            group.heading.is_some_and(|at| {
                                view.panel.everything_rows(group.section)[at]
                                    .label
                                    .resolve(&view.panel.catalog)
                                    == label
                            })
                        })
                        .unwrap();
                    let run = group.heading_run.unwrap();
                    let run = Some((run.start, run.length));
                    let mut title = view.heading(&label, run, false, &ink);
                    let text = color(title.style().text.color.unwrap()).quantized();
                    eprintln!(
                        "{language} {} on {} {:.3} bare {} {:.3}",
                        text.hex(),
                        wash.hex(),
                        ratio(text, wash),
                        surface.hex(),
                        ratio(text, surface)
                    );
                    assert!(ratio(text, wash) >= 4.5);
                    assert!(ratio(text, surface) >= 4.5);
                    // The lifted match stays bold and inherits the active row's text.
                    assert!(view
                        .heading(&label, run, true, &ink)
                        .style()
                        .text
                        .color
                        .is_none());
                    assert!(view
                        .heading(&label, None, false, &ink)
                        .style()
                        .text
                        .color
                        .is_none());
                    view.panel.key("escape", "", false);
                    assert!(view.panel.query.is_none());
                }
            }
        });
    }
}
