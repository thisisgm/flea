//! Stop confirmation titles paint whole at both supported viewport and text sizes.
use super::{
    fix10_tests::{init, real_app, redraw},
    host::Overlay,
    palette::CardPalette,
    press::Press,
};
use crate::palette::Theme;
use flea::i18n::{I18n, Paths};
use flea::ui_logic_file_ops::jobs::Action;
use gpui::{px, size};
use std::{path::Path, sync::Arc};

#[test]
fn jobs_r2_stop_titles_fit_in_every_catalog() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let catalogs = repo.join("i18n");
    let fixture = crate::presentation::fixture::Fixture::new("stop-job-title-fit");
    let language_file = fixture.path().join("language");
    let mut app = real_app();
    init(&mut app);
    let (view, mut cx) = app.add_window_view(|window, _| {
        let palette = CardPalette::from_theme(&window.text_style(), Theme::default(), 8.);
        Overlay::new(Arc::new(super::tests::catalog()), palette, "default")
    });
    let mut count = 0;
    for entry in std::fs::read_dir(&catalogs).unwrap() {
        let entry = entry.unwrap();
        if !entry.path().join("flea.json").is_file() {
            continue;
        }
        let code = entry.file_name().into_string().unwrap();
        std::fs::write(&language_file, format!("{code}\n")).unwrap();
        let catalog = Arc::new(I18n::load(Paths {
            omarchy: repo.join("src/ui_logic_open_with_properties/fixtures"),
            language_file: language_file.clone(),
            catalogs: vec![catalogs.clone()],
        }));
        assert_eq!(catalog.language(), code);
        let title = catalog.tr("jobs.stop.title");
        for (width, height, base) in [(560., 720., 20), (1280., 800., 14)] {
            cx.update(|window, cx| {
                cx.set_global(crate::list::bench::bench_typeface().at_base(base));
                window.set_rem_size(px(base as f32));
                window.set_layout_mirrored(catalog.locale().right_to_left);
            });
            cx.simulate_resize(size(px(width), px(height)));
            view.update(&mut cx, |overlay, _| {
                overlay.catalog = catalog.clone();
                overlay.model.line(
                    &catalog,
                    r#"{"t":"job","job":{"id":13,"kind":"copy","head":"Copying","state":"running"}}"#,
                    0,
                );
                overlay
                    .model
                    .press(&catalog, Press::Job(13, Action::Cancel));
            });
            let samples = redraw(&mut cx);
            let painted = samples.iter().find(|sample| sample.text == title);
            assert_eq!(
                painted.map(|sample| sample.displayed.as_str()),
                Some(title.as_str()),
                "{code} title must paint whole at {width}x{height} text {base}"
            );
            view.update(&mut cx, |overlay, _| {
                overlay.model.key(&catalog, "escape", false)
            });
        }
        count += 1;
    }
    assert_eq!(count, 50);
    fixture.cleanup();
}
