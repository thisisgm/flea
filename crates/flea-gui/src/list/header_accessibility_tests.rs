use super::*;
use crate::{
    list::Typeface,
    window::dispatch::test_shell::{land, open_root},
};
use flea::{protocol::RowFacts, ui_logic_file_search::Mode};
use gpui::TestAppContext;

#[gpui::test]
fn header_accessibility_exposes_visible_sort_buttons_and_the_current_direction(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![RowFacts {
            name: "one".into(),
            ..Default::default()
        }],
        1,
    );
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let element = HeaderElement::new(host.list.clone());
        assert!(element.id().is_some());
        assert_eq!(element.a11y_role(), Some(Role::Group));
        let state = host.list.borrow();
        let frame = HeaderFrame {
            palette: Palette::inherited(&gpui::TextStyle::default(), Theme::default()),
            hair: Hsla::default(),
            metrics: Metrics::for_typeface(&Typeface::omarchy_default()),
            layout: state.header.drawn.layout,
            line: None,
        };
        let mut view = ListView {
            words: state.view.words.clone(),
            order: Order {
                key: "size",
                desc: true,
            },
            ..ListView::default()
        };
        let shown: Vec<_> = columns(&frame, &view, true, false).collect();
        assert_eq!(
            shown.iter().map(|(key, _, _)| *key).collect::<Vec<_>>(),
            ["name", "size", "mtime"]
        );
        let size = &shown[1].1;
        assert_eq!(size.role(), Role::Button);
        assert_eq!(size.label(), Some(view.words.size.as_str()));
        assert_eq!(size.sort_direction(), Some(SortDirection::Descending));
        assert_eq!(size.description(), Some("Sorted descending"));
        assert_eq!(shown[0].1.sort_direction(), None);
        assert!(shown
            .iter()
            .all(|(_, node, _)| node.supports_action(Action::Click)));
        view.order.desc = false;
        let size = columns(&frame, &view, true, false).nth(1).unwrap().1;
        assert_eq!(size.sort_direction(), Some(SortDirection::Ascending));
        assert_eq!(size.description(), Some("Sorted ascending"));
        view.searching = true;
        assert!(columns(&frame, &view, true, false)
            .all(|(_, node, _)| node.is_disabled() && !node.supports_action(Action::Click)));
    });

    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let prior = shell.panes[0].as_ref().unwrap().nav.order;
            shell.header_a11y_sort(0, "kind", window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().nav.order, prior);
            shell.panes[0].as_mut().unwrap().pane.state.search = true;
            shell.header_a11y_sort(0, "size", window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().nav.order, prior);

            let host = shell.panes[0].as_mut().unwrap();
            host.pane.state.search = false;
            host.stopped = true;
            host.search.owner.session.mode = Mode::Typing;
            shell.header_a11y_sort(0, "size", window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            assert_eq!(host.nav.order, prior);
            // Step::SortColumn would close a typing search before checking stopped.
            assert!(host.search.owner.typing());

            host.search.owner.session.mode = Mode::Off;
            host.stopped = false;
            shell.header_a11y_sort(0, "size", window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().nav.order.key, "size");
        })
    });
}

#[gpui::test]
fn header_accessibility_names_the_columns_in_the_order_they_are_drawn(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    let file = RowFacts {
        name: "one".into(),
        ..Default::default()
    };
    land(&shell, &mut cx, "/files", vec![file], 1);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let patch = r#"{"columnOrder":["date","size"]}"#;
            let patch = flea::jsondoc::parse(patch).unwrap();
            let data = flea::uistate::patched(&shell.launch.settings.data, &patch).unwrap();
            shell.apply_settings(data, window, cx);
        });
        window.refresh();
        window.draw(cx);
    });
    shell.read_with(&cx, |shell, _| {
        let state = shell.panes[0].as_ref().unwrap().list.borrow();
        let frame = HeaderFrame {
            palette: Palette::inherited(&gpui::TextStyle::default(), Theme::default()),
            hair: Hsla::default(),
            metrics: Metrics::for_typeface(&Typeface::omarchy_default()),
            layout: state.header.drawn.layout,
            line: None,
        };
        let keys: Vec<_> = columns(&frame, &state.view, true, false)
            .map(|c| c.0)
            .collect();
        assert_eq!(keys, ["name", "mtime", "size"]);
    });
}
