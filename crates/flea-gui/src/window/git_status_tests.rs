use super::*;
use crate::{
    backend::{Backend, Event as BackendEvent},
    list::{pane::Held, Shown},
    window::dispatch::test_shell::{land, open_root},
};
use flea::{
    jsondoc::{self, Json},
    protocol::RowFacts,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::rc::Rc;

type Lines = Box<dyn FnMut() -> Option<String>>;

fn file(name: &str) -> RowFacts {
    RowFacts {
        name: name.into(),
        icon: "text-plain".into(),
        mode: 0o100644,
        size: 64,
        ..RowFacts::default()
    }
}

fn drain(requests: &mut Lines) -> Vec<Json> {
    std::iter::from_fn(&mut *requests)
        .filter_map(|line| jsondoc::parse(&line).ok())
        .collect()
}

fn of<'a>(asks: &'a [Json], command: &str) -> Vec<&'a Json> {
    asks.iter()
        .filter(|ask| ask.get("c").and_then(Json::as_str) == Some(command))
        .collect()
}

fn id(ask: &Json) -> usize {
    ask.get("id")
        .and_then(Json::as_f64)
        .expect("Git request has a numeric ID") as usize
}

fn paths_of(ask: &Json) -> Vec<String> {
    ask.get("paths")
        .and_then(Json::as_array)
        .expect("Git rows request has a paths array")
        .iter()
        .filter_map(Json::as_str)
        .map(str::to_owned)
        .collect()
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked_with_frame();
}

fn answer(shell: &Entity<Shell>, cx: &mut VisualTestContext, line: String) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(0, BackendEvent::Producer(line), window, cx)
        })
    });
    draw(cx);
}

fn ready_pane(
    cx: &mut TestAppContext,
    rows: Vec<RowFacts>,
) -> (Entity<Shell>, VisualTestContext, Lines) {
    let (shell, mut cx) = open_root(cx, "default");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let (backend, requests) = Backend::test_lines();
    let mut requests: Lines = Box::new(requests);
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().expect("test pane is open").backend = Some(backend);
        shell.launch.settings.data =
            flea::uistate::patched(&shell.launch.settings.data, &Json::Obj(Vec::new()))
                .expect("empty settings patch is valid");
    });
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.change_settings(
                Json::Obj(vec![("showGitStatus".into(), Json::Bool(true))]),
                window,
                cx,
            )
        })
    });
    land(&shell, &mut cx, "/files", rows, 1);
    draw(&mut cx);
    let asks = drain(&mut requests);
    let status_id = id(of(&asks, "gitstatus")
        .last()
        .expect("Git status request was sent"));
    answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"gitstatus","id":{status_id},"path":"/files","ok":true,"root":"/files","label":"main"}}"#
        ),
    );
    let asks = drain(&mut requests);
    let rows_id = id(of(&asks, "gitrows")
        .last()
        .expect("Git rows request was sent"));
    answer(
        &shell,
        &mut cx,
        format!(r#"{{"t":"gitrows","id":{rows_id},"path":"/files","ok":true,"marks":[]}}"#),
    );
    drain(&mut requests);
    (shell, cx, requests)
}

#[test]
fn paths_match_checks_root_folder_lengths_and_names_without_allocation() {
    let held = Held {
        listing: 1,
        total: 2,
        start: 0,
        rows: vec![file("alpha.txt"), file("beta.txt")],
    };
    let visible = vec![
        Shown {
            painted_mark: Default::default(),
            index: 0,
            view: 0,
            prepared: None,
            clip: None,
            state: Default::default(),
            bold_match: false,
            picture: None,
            plugin_icon: None,
            emblems: [None, None],
        },
        Shown {
            painted_mark: Default::default(),
            index: 1,
            view: 1,
            prepared: None,
            clip: None,
            state: Default::default(),
            bold_match: false,
            picture: None,
            plugin_icon: None,
            emblems: [None, None],
        },
    ];
    let normal = vec!["/files/alpha.txt".into(), "/files/beta.txt".into()];
    assert!(paths_match("/files", &visible, &held, &normal));
    assert!(!paths_match("/files", &visible, &held, &normal[..1]));
    assert!(!paths_match(
        "/files",
        &visible,
        &held,
        &[
            "/files/alpha.txt".into(),
            "/files/beta.txt".into(),
            "/files/extra.txt".into()
        ]
    ));
    assert!(!paths_match(
        "/files",
        &visible,
        &held,
        &["/files/alpha.txt".into(), "/files/gamma.txt".into()]
    ));
    assert!(paths_match(
        "/",
        &visible,
        &held,
        &["/alpha.txt".into(), "/beta.txt".into()]
    ));
    assert!(!paths_match(
        "/",
        &visible,
        &held,
        &["//alpha.txt".into(), "/beta.txt".into()]
    ));
}

#[gpui::test]
fn unchanged_viewport_triggers_zero_rebuilds_across_render_ticks(cx: &mut TestAppContext) {
    let rows: Vec<_> = (0..60).map(|i| file(&format!("row-{i:03}.txt"))).collect();
    let (shell, mut cx, mut requests) = ready_pane(cx, rows);
    let baseline = shell.read_with(&cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .expect("test pane is open")
            .git
            .path_rebuilds
    });
    assert_eq!(baseline, 1);

    for _ in 0..50 {
        shell.update(&mut cx, |shell, _| shell.sync_git());
    }
    let after = shell.read_with(&cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .expect("test pane is open")
            .git
            .path_rebuilds
    });
    assert_eq!(after, baseline, "unchanged viewport must not rebuild paths");
    assert!(of(&drain(&mut requests), "gitrows").is_empty());
}

#[gpui::test]
fn scroll_filter_listing_and_row_mutation_invalidate_and_refresh_git_paths(
    cx: &mut TestAppContext,
) {
    let rows: Vec<_> = (0..80).map(|i| file(&format!("row-{i:03}.txt"))).collect();
    let (shell, mut cx, mut requests) = ready_pane(cx, rows);

    // 1. Scroll moves the visible range and triggers a fresh gitrows request once painted.
    shell.update(&mut cx, |shell, _| {
        shell.panes[0]
            .as_mut()
            .expect("test pane is open")
            .pane
            .scroll_to(31. * 35.);
    });
    draw(&mut cx);
    draw(&mut cx);
    let asks = drain(&mut requests);
    let scrolled = of(&asks, "gitrows");
    assert_eq!(scrolled.len(), 1, "scroll must refresh gitrows");
    let scrolled_paths = paths_of(scrolled[0]);
    assert!(
        scrolled_paths.iter().any(|p| p == "/files/row-040.txt"),
        "scrolled paths did not include moved viewport: {scrolled_paths:?}"
    );
    answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"gitrows","id":{},"path":"/files","ok":true,"marks":[]}}"#,
            id(scrolled[0])
        ),
    );
    drain(&mut requests);

    // 2. Filter narrows the visible slice and refreshes gitrows once painted.
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().expect("test pane is open");
        host.pane.scroll_to(0.);
        host.filter.shown = Some(Rc::from([2usize, 5usize, 9usize]));
    });
    draw(&mut cx);
    draw(&mut cx);
    let asks = drain(&mut requests);
    let filtered = of(&asks, "gitrows");
    assert_eq!(filtered.len(), 1, "filter change must refresh gitrows");
    assert_eq!(
        paths_of(filtered[0]),
        vec![
            "/files/row-002.txt".to_string(),
            "/files/row-005.txt".to_string(),
            "/files/row-009.txt".to_string(),
        ]
    );
    answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"gitrows","id":{},"path":"/files","ok":true,"marks":[]}}"#,
            id(filtered[0])
        ),
    );
    drain(&mut requests);

    // 3. Row mutation inside the same listing refreshes gitrows even when count and bounds stay equal.
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().expect("test pane is open");
        let mut mutated = host.pane.held.rows.clone();
        mutated[5].name = "renamed-005.txt".into();
        host.pane.held = Rc::new(Held {
            listing: host.pane.held.listing,
            total: host.pane.held.total,
            start: host.pane.held.start,
            rows: mutated,
        });
    });
    draw(&mut cx);
    let asks = drain(&mut requests);
    let mutated = of(&asks, "gitrows");
    assert_eq!(mutated.len(), 1, "row mutation must refresh gitrows");
    assert_eq!(
        paths_of(mutated[0]),
        vec![
            "/files/row-002.txt".to_string(),
            "/files/renamed-005.txt".to_string(),
            "/files/row-009.txt".to_string(),
        ]
    );
    answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"gitrows","id":{},"path":"/files","ok":true,"marks":[]}}"#,
            id(mutated[0])
        ),
    );
    drain(&mut requests);

    // 4. Directory / listing change invalidates and asks fresh gitstatus + gitrows.
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().expect("test pane is open");
        host.filter.shown = None;
        let now = host.pane.now();
        assert!(host.pane.begin("/other".into(), Default::default(), now));
    });
    land(&shell, &mut cx, "/other", vec![file("fresh.txt")], 2);
    draw(&mut cx);
    let asks = drain(&mut requests);
    let next_status = of(&asks, "gitstatus");
    assert_eq!(next_status.len(), 1, "new folder must request gitstatus");
    answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"gitstatus","id":{},"path":"/other","ok":true,"root":"/other","label":"main"}}"#,
            id(next_status[0])
        ),
    );
    let asks = drain(&mut requests);
    let next_rows = of(&asks, "gitrows");
    assert_eq!(next_rows.len(), 1, "new folder must request gitrows");
    assert_eq!(paths_of(next_rows[0]), vec!["/other/fresh.txt".to_string()]);
}

#[test]
fn joined_eq_matches_join_at_path_boundaries() {
    use crate::navigation::history::join;

    for base in ["/", "/dir/", "/dir"] {
        for name in ["file", "nested/file"] {
            let full = join(base, name);
            assert!(super::joined_eq(base, name, &full), "{full}");
            assert!(!super::joined_eq(base, name, &format!("{full}.bak")));
            let extra_slash = format!("{base}//{name}");
            assert!(!super::joined_eq(base, name, &extra_slash));
        }
    }
}
