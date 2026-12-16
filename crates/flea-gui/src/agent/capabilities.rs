//! Static Tier 0/1/2 capability metadata for browser and picker surfaces.
use super::{ActionSpec, ParamSpec, Tier};
use crate::visual::{number, object};
use flea::jsondoc::Json;

pub struct SurfaceSpec {
    pub id: &'static str,
    pub actions: &'static [ActionSpec],
}

const NO_PARAMS: &[ParamSpec] = &[];

const PATH_PARAM: &[ParamSpec] = &[ParamSpec {
    name: "path",
    kind: "string",
    required: true,
}];

const VIEW_PARAM: &[ParamSpec] = &[ParamSpec {
    name: "view",
    kind: "string",
    required: true,
}];

const INDEX_PARAM: &[ParamSpec] = &[ParamSpec {
    name: "index",
    kind: "integer",
    required: true,
}];

const QUERY_PARAM: &[ParamSpec] = &[ParamSpec {
    name: "query",
    kind: "string",
    required: true,
}];

pub const WINDOW_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "set_view",
    tier: Tier::Navigate,
    confirm_template: None,
    params: VIEW_PARAM,
}];

pub const PANE_ACTIONS: &[ActionSpec] = &[
    ActionSpec {
        name: "open_path",
        tier: Tier::Navigate,
        confirm_template: None,
        params: PATH_PARAM,
    },
    ActionSpec {
        name: "select_row",
        tier: Tier::Navigate,
        confirm_template: None,
        params: INDEX_PARAM,
    },
    ActionSpec {
        name: "trash",
        tier: Tier::Mutate,
        confirm_template: Some("Move selected items to Trash"),
        params: NO_PARAMS,
    },
];

pub const TABS_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "switch_tab",
    tier: Tier::Navigate,
    confirm_template: None,
    params: INDEX_PARAM,
}];

pub const RAIL_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "open_place",
    tier: Tier::Navigate,
    confirm_template: None,
    params: INDEX_PARAM,
}];

pub const SEARCH_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "set_query",
    tier: Tier::Navigate,
    confirm_template: None,
    params: QUERY_PARAM,
}];

pub const QUICK_LOOK_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "close",
    tier: Tier::Navigate,
    confirm_template: None,
    params: NO_PARAMS,
}];

pub const PREVIEW_COLUMN_ACTIONS: &[ActionSpec] = &[];

pub const SETTINGS_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "close",
    tier: Tier::Navigate,
    confirm_template: None,
    params: NO_PARAMS,
}];

pub const STATUS_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "dismiss_notice",
    tier: Tier::Navigate,
    confirm_template: None,
    params: NO_PARAMS,
}];

pub const RENAME_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "cancel",
    tier: Tier::Navigate,
    confirm_template: None,
    params: NO_PARAMS,
}];

pub const PROPERTIES_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "close",
    tier: Tier::Navigate,
    confirm_template: None,
    params: NO_PARAMS,
}];

pub const TRASH_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "close",
    tier: Tier::Navigate,
    confirm_template: None,
    params: NO_PARAMS,
}];

pub const UNLOCK_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "cancel",
    tier: Tier::Navigate,
    confirm_template: None,
    params: NO_PARAMS,
}];

pub const SHARE_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "close",
    tier: Tier::Navigate,
    confirm_template: None,
    params: NO_PARAMS,
}];

pub const DIALOGS_ACTIONS: &[ActionSpec] = &[ActionSpec {
    name: "cancel_dialog",
    tier: Tier::Navigate,
    confirm_template: None,
    params: NO_PARAMS,
}];

pub const PICKER_ACTIONS: &[ActionSpec] = &[
    ActionSpec {
        name: "open_path",
        tier: Tier::Navigate,
        confirm_template: None,
        params: PATH_PARAM,
    },
    ActionSpec {
        name: "accept_picker",
        tier: Tier::Mutate,
        confirm_template: Some("Accept file picker selection"),
        params: NO_PARAMS,
    },
];

pub const BROWSER_SURFACES: &[SurfaceSpec] = &[
    SurfaceSpec {
        id: "window",
        actions: WINDOW_ACTIONS,
    },
    SurfaceSpec {
        id: "pane.0",
        actions: PANE_ACTIONS,
    },
    SurfaceSpec {
        id: "pane.1",
        actions: PANE_ACTIONS,
    },
    SurfaceSpec {
        id: "tabs",
        actions: TABS_ACTIONS,
    },
    SurfaceSpec {
        id: "rail",
        actions: RAIL_ACTIONS,
    },
    SurfaceSpec {
        id: "search",
        actions: SEARCH_ACTIONS,
    },
    SurfaceSpec {
        id: "quick_look",
        actions: QUICK_LOOK_ACTIONS,
    },
    SurfaceSpec {
        id: "preview_column",
        actions: PREVIEW_COLUMN_ACTIONS,
    },
    SurfaceSpec {
        id: "settings",
        actions: SETTINGS_ACTIONS,
    },
    SurfaceSpec {
        id: "status",
        actions: STATUS_ACTIONS,
    },
    SurfaceSpec {
        id: "rename",
        actions: RENAME_ACTIONS,
    },
    SurfaceSpec {
        id: "properties",
        actions: PROPERTIES_ACTIONS,
    },
    SurfaceSpec {
        id: "trash",
        actions: TRASH_ACTIONS,
    },
    SurfaceSpec {
        id: "unlock",
        actions: UNLOCK_ACTIONS,
    },
    SurfaceSpec {
        id: "share",
        actions: SHARE_ACTIONS,
    },
    SurfaceSpec {
        id: "dialogs",
        actions: DIALOGS_ACTIONS,
    },
];

pub const PICKER_SURFACES: &[SurfaceSpec] = &[SurfaceSpec {
    id: "picker",
    actions: PICKER_ACTIONS,
}];

const TIER0_METHODS: &[&str] = &[
    "agent.ping",
    "agent.hello",
    "agent.capabilities",
    "agent.snapshot",
    "agent.diff",
    "agent.query",
    "agent.wait",
];

fn param_json(param: &ParamSpec) -> Json {
    object([
        ("name", Json::Str(param.name.into())),
        ("type", Json::Str(param.kind.into())),
        ("required", Json::Bool(param.required)),
    ])
}

pub fn action_json(action: &ActionSpec) -> Json {
    let mut fields = vec![
        ("name".into(), Json::Str(action.name.into())),
        ("tier".into(), number(action.tier.code())),
        ("enabled".into(), Json::Bool(action.tier == Tier::Read)),
        (
            "params".into(),
            Json::Arr(action.params.iter().map(param_json).collect()),
        ),
    ];
    if let Some(confirm) = action.confirm_template {
        fields.push(("confirm".into(), Json::Str(confirm.into())));
    }
    Json::Obj(fields)
}

pub(crate) fn policy_json() -> Json {
    object([
        ("tier0", Json::Bool(true)),
        ("tier1", Json::Bool(false)),
        ("tier2", Json::Bool(false)),
    ])
}

pub fn catalog(role: &str) -> Json {
    let specs = if role == "picker" {
        PICKER_SURFACES
    } else {
        BROWSER_SURFACES
    };
    let surfaces = specs
        .iter()
        .map(|spec| {
            object([
                ("id", Json::Str(spec.id.into())),
                (
                    "actions",
                    Json::Arr(spec.actions.iter().map(action_json).collect()),
                ),
            ])
        })
        .collect();
    object([
        ("protocol", Json::Str("flea-agent".into())),
        ("version", number(1)),
        ("role", Json::Str(role.into())),
        ("policy", policy_json()),
        (
            "methods",
            Json::Arr(
                TIER0_METHODS
                    .iter()
                    .map(|&name| Json::Str(name.into()))
                    .collect(),
            ),
        ),
        ("surfaces", Json::Arr(surfaces)),
    ])
}
