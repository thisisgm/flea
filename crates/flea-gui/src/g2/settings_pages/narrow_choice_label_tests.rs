//! Both plain and bold search labels stay inside their drawn choice rows.
use super::{
    panel::Panel,
    seams::{Facts, MemoryStore},
    view::SettingsView,
};
use crate::{list::bench, window::window_controls::tests::drive::catalog};
use flea::ui_logic_settings_pages::{pages::SECTIONS, rows::Kind};
use gpui::{px, size, Entity, VisualTestContext};
use std::{borrow::Cow, collections::HashMap};

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx));
}

fn check_label(
    view: &Entity<SettingsView>,
    cx: &mut VisualTestContext,
    id: &str,
    selectors: &mut HashMap<String, &'static str>,
) -> Option<String> {
    let selector = selectors
        .entry(id.to_owned())
        .or_insert_with(|| Box::leak(format!("settings-label-{id}").into_boxed_str()));
    let label = cx
        .debug_bounds(selector)
        .expect("choice label was laid out");
    let row = view.read_with(cx, |view, _| {
        view.probe
            .bounds(&format!("row:{id}"))
            .expect("choice row was laid out")
    });
    (label.top() < row.top() - px(0.5) || label.bottom() > row.bottom() + px(0.5))
        .then(|| format!("{id} label {label:?}, row {row:?}"))
}

#[test]
fn narrow_settings_choice_labels_stay_inside_their_rows() {
    let roster = flea::jsondoc::parse(include_str!(
        "../../../../../src/i18n/fixtures/locales.json"
    ))
    .unwrap();
    let roster = roster.as_object().unwrap();
    assert_eq!(roster.len(), 50);
    let mut app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    let mut selectors = HashMap::new();
    let mut failures = Vec::new();
    let mut checked = [0; 2];
    for code in roster
        .iter()
        .map(|(code, _)| code.as_str())
        .chain(["pseudo"])
    {
        let catalog = if code == "pseudo" {
            catalog(code)
        } else {
            crate::row::fit_tests::catalog(code)
        };
        let rtl = catalog.locale().right_to_left;
        let panel = Panel::new(
            Box::new(MemoryStore::new(flea::jsondoc::Json::Null)),
            Facts::default(),
            catalog,
        );
        let (view, mut cx) = app.add_window_view(|window, cx| {
            window.activate_window();
            window.set_layout_mirrored(rtl);
            SettingsView::new(panel, cx)
        });
        for (width, text) in [(500., 14), (560., 14), (500., 20), (560., 20)] {
            cx.simulate_resize(size(px(width), px(720.)));
            let mut choices = Vec::new();
            for (index, section) in SECTIONS.iter().enumerate() {
                view.update(&mut cx, |view, cx| {
                    view.typeface = bench::bench_typeface().at_base(text);
                    view.panel.query = None;
                    view.panel.show_section(section.id);
                    cx.notify();
                });
                draw(&mut cx);
                let first = choices.len();
                view.read_with(&cx, |view, _| {
                    choices.extend(
                        view.panel
                            .rows
                            .iter()
                            .enumerate()
                            .filter(|(_, row)| row.kind == Kind::Choice)
                            .map(|(at, row)| {
                                (
                                    index,
                                    at,
                                    row.id.clone(),
                                    row.label.resolve(&view.panel.catalog),
                                )
                            }),
                    );
                });
                for (_, _, id, _) in &choices[first..] {
                    checked[0] += 1;
                    if let Some(failure) = check_label(&view, &mut cx, id, &mut selectors) {
                        failures.push(format!("{code} {width} t{text} plain {failure}"));
                    }
                }
            }
            for (section, row, id, label) in choices {
                view.update(&mut cx, |view, cx| {
                    view.panel.query_changed(label);
                    let mut first = 0;
                    for group in &view.panel.results {
                        if group.section == section
                            && let Some(at) = group
                                .hits
                                .iter()
                                .position(|hit| hit.row == row && hit.run.is_some())
                        {
                            view.panel.hit = first + at;
                            break;
                        }
                        first += group.hits.len().max(1);
                    }
                    assert_eq!(view.panel.hit_target(), Some((section, row)), "{code} {id}");
                    cx.notify();
                });
                draw(&mut cx);
                checked[1] += 1;
                if let Some(failure) = check_label(&view, &mut cx, &id, &mut selectors) {
                    failures.push(format!("{code} {width} t{text} bold {failure}"));
                }
            }
        }
        cx.update(|window, _| window.remove_window());
    }
    assert!(
        checked[0] >= 5_000 && checked[0] == checked[1],
        "{checked:?}"
    );
    assert!(
        failures.is_empty(),
        "{} overflows in {checked:?} plain and bold choice labels; first cases: {:#?}",
        failures.len(),
        &failures[..failures.len().min(12)],
    );
    println!(
        "Checked {} plain and {} bold choice labels.",
        checked[0], checked[1]
    );
}
