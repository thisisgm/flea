//! The mounted footer keeps localized Copy receipts, Undo and Jobs readable in a narrow window.
use super::*;
use crate::row::fit_tests::catalog;
use flea::jsondoc::{self, Json};
use gpui::{px, size};

fn set_locale(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    catalog: std::sync::Arc<flea::i18n::I18n>,
) {
    handle
        .update(cx, |root, _, cx| {
            root.shell.update(cx, |shell, cx| {
                let snapshot = crate::window::locale::Snapshot {
                    revision: shell.locale.revision + 1,
                    catalog,
                };
                shell.apply_locale(snapshot, cx);
            });
        })
        .expect("locale applied");
}

#[gpui::test]
fn jobs_r5_all_locales_fit_undo_and_jobs_at_560_b20(cx: &mut TestAppContext) {
    let handle = open_footer(cx, 20);
    let english = catalog("en");
    assert_eq!(english.roster().len(), 50);
    let mut clipped = Vec::new();
    for language in english.roster() {
        let catalog = catalog(&language.code);
        assert_eq!(catalog.language(), language.code);
        set_locale(cx, handle, catalog.clone());
        let receipt = catalog.tr_args("jobs.done.copied", &["quarterly archive report.zip"]);
        let template = catalog.tr("jobs.done.copied");
        let (before, after) = template.split_once("%1").expect("Copy receipt template");
        let trim = |c: char| c.is_whitespace() || matches!(c, '\u{2066}'..='\u{2069}');
        let operation = before.trim_matches(trim);
        let operation = if operation.is_empty() {
            after.trim_matches(trim)
        } else {
            operation
        };
        for selected in [false, true] {
            handle
                .update(cx, |root, _, cx| {
                    root.shell.update(cx, |shell, cx| {
                        let selection = &mut shell.panes[0].as_mut().expect("pane").selected;
                        selection.clear();
                        if selected {
                            selection.push(0);
                        }
                        cx.notify();
                    });
                })
                .expect("selection applied");
            notice(cx, handle, &receipt, Hint::Undo);
            handle
                .update(cx, |root, window, cx| {
                    let shell = root.shell.read(cx);
                    let footer = shell.surfaces[0].footer.as_ref().expect("footer").read(cx);
                    assert_eq!(footer.selected, usize::from(selected));
                    assert_eq!(footer.width, 560.);
                    let lane = footer.painted.get("lane").expect("message lane").bounds;
                    let line = footer.message_line().read(cx);
                    assert_eq!(line.typeface().base, px(20.));
                    for part in ["undo", "jobs"] {
                        let text = line.painted.get(part).expect(part);
                        if text.bounds.left() < lane.left()
                            || text.bounds.right() > lane.right()
                            || f32::from(text.bounds.size.width) < text.implicit_width
                        {
                            clipped.push(format!("{} selected={selected} {part}", language.code));
                        }
                    }
                    let primary = line.painted.get("primary");
                    let width = crate::g2::status_feedback::caption::measure(
                        operation.to_owned().into(),
                        line.typeface().font.clone(),
                        line.typeface().caption,
                        px(0.),
                        window,
                    );
                    if primary.as_ref().is_none_or(|text| {
                        text.bounds.left() < lane.left()
                            || f32::from(text.bounds.size.width) < width
                    }) {
                        clipped.push(format!(
                            "{} selected={selected} notice needs {width}px, has {:?}, lane={lane:?}",
                            language.code,
                            primary.map(|text| text.bounds)
                        ));
                    }
                })
                .expect("mounted message line");
        }
    }
    assert!(clipped.is_empty(), "clipped footer words: {clipped:?}");
}

#[gpui::test]
fn jobs_r5_disk_compacts_against_its_own_cap(cx: &mut TestAppContext) {
    let handle = open_footer(cx, 20);
    VisualTestContext::from_window(handle.into(), cx).simulate_resize(size(px(1280.), px(800.)));
    handle
        .update(cx, |root, _, cx| {
            root.shell.update(cx, |shell, cx| {
                let host = shell.panes[0].as_ref().expect("pane");
                let facts = crate::backend::status::Filesystem {
                    class: String::new(),
                    tagable: None,
                    path: host.path.clone(),
                    name: "External archive for long-term project backups and media files".into(),
                    free: Some(1_073_741_824),
                };
                shell.surfaces[0].filesystem = crate::window::status::Filesystem::settled_fixture(
                    facts,
                    host.pane.held.listing,
                );
                cx.notify();
            });
        })
        .expect("filesystem facts");
    assert!(drawn(cx, handle));
    handle
        .update(cx, |root, _, cx| {
            let shell = root.shell.read(cx);
            let footer = shell.surfaces[0].footer.as_ref().expect("footer").read(cx);
            let disk = footer
                .painted
                .get("disk")
                .expect("free space stays visible");
            assert_eq!(disk.text.as_ref(), "1.1 GB free");
            assert!(f32::from(disk.bounds.size.width) >= disk.implicit_width);
        })
        .expect("disk label");
}

#[test]
fn jobs_r5_compact_selection_uses_singular_and_plural() {
    for (language, one, two) in [
        ("en", "1 selected", "2 selected"),
        ("it", "1 selezionato", "2 selezionati"),
        ("es-MX", "1 seleccionado", "2 seleccionados"),
        ("pt", "1 selecionado", "2 selecionados"),
        ("pt-BR", "1 selecionado", "2 selecionados"),
        ("ro", "1 selectat", "2 selectate"),
    ] {
        let catalog = catalog(language);
        for (count, text) in [(1, one), (2, two)] {
            assert_eq!(
                crate::strips::status_host::selection_count(&catalog, count),
                text,
                "{language} count {count}"
            );
        }
    }
}

#[gpui::test]
fn jobs_r5_trash_relabels_its_mounted_jobs_button(cx: &mut TestAppContext) {
    let (backend, _received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    crate::g2::trash_browser::join_tests::opened(cx, handle);
    VisualTestContext::from_window(handle.into(), cx).simulate_accessibility_activation();
    job(
        cx,
        handle,
        13,
        r#""kind":"emptyTrash","head":"Emptying Trash","state":"running""#,
    );
    advance(cx, handle, 150);
    for (language, label, head) in [
        ("en", "1 job", "Emptying Trash"),
        ("de", "1 Auftrag", "Papierkorb wird geleert"),
    ] {
        set_locale(cx, handle, catalog(language));
        cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .expect("draw Trash");
        handle
            .update(cx, |root, window, cx| {
                let shell = root.shell.read(cx);
                let footer = shell.surfaces[0].footer.as_ref().expect("footer").read(cx);
                let trash = shell.trash.as_ref().expect("mounted Trash");
                assert_eq!(footer.message_line(), trash.messages);
                let line = trash.messages.read(cx);
                assert_eq!(
                    line.painted.get("jobs").expect("Jobs count").text.as_ref(),
                    label
                );
                assert_eq!(
                    line.painted
                        .get("primary")
                        .expect("running head")
                        .text
                        .as_ref(),
                    head
                );
                let tree = window.debug_a11y_tree_json().expect("a11y tree");
                let tree = jsondoc::parse(&tree).expect("a11y JSON");
                let nodes = tree
                    .get("nodes")
                    .and_then(Json::as_object)
                    .expect("a11y nodes");
                assert!(
                    nodes.iter().any(|(_, node)| {
                        let Some(aria) = node.get("aria") else {
                            return false;
                        };
                        aria.get("role").and_then(Json::as_str) == Some("Button")
                            && aria.get("label").and_then(Json::as_str) == Some(label)
                    }),
                    "{language} Jobs button label in the a11y tree"
                );
            })
            .expect("mounted Trash footer");
    }
}
