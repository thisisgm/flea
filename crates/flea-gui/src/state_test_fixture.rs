//! Shared mounted Shell setup retains real backend, executor and lifecycle bindings.
use super::{Arguments, Settings};
use crate::{
    backend::Backend,
    list::seam::Seam,
    state::{labels, Shell},
    window::{
        composition::Slots,
        lifecycle::Lifecycle,
        locale::Snapshot,
        pane::PaneHost,
        startup::{Launch, View},
    },
};
use flea::{
    jsondoc::Json, protocol::Reply, ui_logic_custom_actions::rows::ID as ACTIONS,
    ui_logic_settings_pages::pages::hidden,
};
use gpui::{Context, SharedString};
use std::sync::Arc;

// The shared backend recorder has no Actions producer. Discovery tests supply their own menu state.
pub(crate) fn without_custom_actions(mut data: Json) -> Json {
    let mut ids = hidden(&data);
    if ids.iter().any(|id| id == ACTIONS) {
        return data;
    }
    ids.push(ACTIONS.into());
    let patch = Json::Obj(vec![(
        "menu".into(),
        Json::Obj(vec![(
            "hidden".into(),
            Json::Arr(ids.into_iter().map(Json::Str).collect()),
        )]),
    )]);
    crate::g2::settings_pages::seams::merge(&mut data, &patch);
    data
}

pub(crate) fn shell_with(backend: Backend, cx: &mut Context<Shell>) -> Shell {
    let locale = Snapshot {
        revision: 1,
        catalog: Arc::new(crate::test_catalogs::english()),
    };
    let settings = Settings::from_json(without_custom_actions(Json::Obj(Vec::new())));
    let launch = Launch::resolve(
        settings,
        Arguments {
            path: Some("/files".into()),
            select: None,
        },
        "/home/test",
    );
    let mut host = PaneHost::new("/files".into(), None, 620., &locale);
    host.pane.use_executor(cx.background_executor().clone());
    host.backend = Some(backend);
    host.pane
        .receive(Reply::Listed {
            path: "/files".into(),
            total: 1000,
        })
        .unwrap();
    host.pane
        .receive(Reply::Rows {
            start: 0,
            rows: vec![
                flea::protocol::RowFacts {
                    source: Some("1:2:32768".into()),
                    ..Default::default()
                };
                320
            ],
            listing: 2,
        })
        .unwrap();
    let mut lifecycle = Lifecycle::default();
    lifecycle.attach(0);
    Shell {
        first_frame: crate::window::first_frame::FirstFrame::Presented,
        agent: Default::default(),
        capture: crate::capture::Capture::default(),
        visual: crate::visual::Visual::default(),
        name_tip: Default::default(),
        presentation: Default::default(),
        strip: crate::tabs::host::Host::new(&launch.settings, &launch.paths[0]),
        path_labels: launch.paths.clone().map(SharedString::from),
        launch,
        locale: locale.clone(),
        labels: labels(&locale),
        slots: Slots::default(),
        chrome: Default::default(),
        chrome_move: Default::default(),
        lifecycle,
        view: View::List,
        focus_side: 0,
        grows: Default::default(),
        bands: Default::default(),
        keyboard: Default::default(),
        input: Default::default(),
        panes: [Some(host), None],
        surfaces: Default::default(),
        menu: Default::default(),
        plugins: Default::default(),
        user_keys: Default::default(),
        overlay: None,
        quick_look: None,
        output: Default::default(),
        permissions: Default::default(),
        operations: Default::default(),
        rename: Default::default(),
        properties: None,
        clipboard: Default::default(),
        settings: Default::default(),
        trash: None,
        rail: None,
        corner: crate::g2::settings_pages::seams::COMPOSITOR_CORNER_DEFAULT,
        focus: cx.focus_handle(),
        seam: Seam::new(),
        ipc_events: None,
        _ipc_reader: None,
        pending_ipc: Vec::new(),
        ipc_watch_timer: None,
        ipc_cold: false,
        _locale_reader: None,
        locale_service: None,
        presentation_service: None,
        _presentation_reader: None,
        font_key: None,
        _app_quit: None,
        deadlines: [None, None],
        midnight: None,
        opener: Default::default(),
        run_card: None,
        open_with: None,
        open_with_launch: [None; 2],
        device_release: Default::default(),
        dual_focus: crate::dual::focus::Focus::new(cx),
        dual_pending: false,
        dual_written: None,
        dual_drag: None,
        dual_hover: false,
        list_preview: Default::default(),
        sidebar: Default::default(),
        dual_blur: None,
    }
}
