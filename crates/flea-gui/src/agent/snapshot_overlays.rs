//! Overlay, modal, settings, status, and secret-redacted Tier 0 surface collectors.
use super::{
    capabilities,
    redact::{redact_secret, sanitize_text},
    snapshot::MAX_ROW_LIMIT,
    SurfaceState,
};
use crate::{
    g2::{device_rail::unlock::Phase as UnlockPhase, file_ops::model::Dialog as OpsDialog},
    state::Shell,
    visual::{number, object},
};
use flea::{jsondoc::Json, ui_logic_settings_pages::pages::SECTIONS};
use gpui::App;

pub(super) fn trash_open(shell: &Shell, cx: &App) -> bool {
    shell
        .trash
        .as_ref()
        .is_some_and(|host| host.pane.read(cx).view().opened)
}

pub(super) fn share_open(shell: &Shell, cx: &App) -> bool {
    shell
        .rail
        .as_ref()
        .and_then(|rail| rail.network.as_ref())
        .is_some_and(|network| network.card.read(cx).model.opened)
}

pub(super) fn dialogs_open(shell: &Shell, cx: &App) -> bool {
    shell.run_card.is_some()
        || shell.open_with.is_some()
        || shell.menu_opened()
        || shell.plugins.input.is_some()
        || shell.permissions_state(cx).is_some()
        || shell
            .overlay
            .as_ref()
            .is_some_and(|overlay| overlay.read(cx).model.dialog.is_some())
}

pub(super) fn collect_settings(shell: &Shell, cx: &App) -> SurfaceState {
    if !shell.settings.opened {
        return SurfaceState::closed("settings", capabilities::SETTINGS_ACTIONS);
    }
    let sections: Vec<Json> = SECTIONS
        .iter()
        .map(|section| Json::Str(section.id.into()))
        .collect();
    let mut fields = vec![("sections".into(), Json::Arr(sections))];
    if let Some(panel_entity) = shell.settings.panel.as_ref() {
        let panel = &panel_entity.read(cx).panel;
        fields.push(("section".into(), Json::Str(panel.section.into())));
        fields.push(("cursor".into(), number(panel.cursor)));
        let rows: Vec<Json> = panel
            .rows
            .iter()
            .take(MAX_ROW_LIMIT)
            .map(|row| {
                object([
                    ("id", Json::Str(sanitize_text(&row.id))),
                    (
                        "label",
                        Json::Str(sanitize_text(&row.label.resolve(&panel.catalog))),
                    ),
                    (
                        "value",
                        Json::Str(sanitize_text(&row.value.resolve(&panel.catalog))),
                    ),
                    ("on", Json::Bool(row.on)),
                    ("available", Json::Bool(row.available)),
                ])
            })
            .collect();
        fields.push(("rows".into(), Json::Arr(rows)));
    }
    SurfaceState {
        id: "settings",
        open: true,
        modal: true,
        agent_forbidden: false,
        fields: Json::Obj(fields),
        actions: capabilities::SETTINGS_ACTIONS,
    }
}

pub(super) fn collect_status(shell: &Shell, cx: &App) -> SurfaceState {
    let focused = shell.panes[shell.focus_side].as_ref();
    let primary = shell
        .trash_message()
        .or_else(|| focused.map(|host| host.status.clone()))
        .unwrap_or_default();
    let is_error = focused.is_some_and(|host| host.error.is_some());
    let busy_jobs = shell.overlay.as_ref().map_or(0, |overlay| {
        overlay
            .read(cx)
            .model
            .jobs
            .rows
            .iter()
            .filter(|row| flea::ui_logic_file_ops::jobs::unfinished(row))
            .count()
    });
    SurfaceState {
        id: "status",
        open: true,
        modal: false,
        agent_forbidden: false,
        fields: object([
            ("primary", Json::Str(sanitize_text(primary.as_ref()))),
            ("is_error", Json::Bool(is_error)),
            ("busy_jobs_count", number(busy_jobs)),
        ]),
        actions: capabilities::STATUS_ACTIONS,
    }
}

pub(super) fn collect_rename(shell: &Shell) -> SurfaceState {
    if let Some(edit) = shell.rename.edit.as_ref() {
        return SurfaceState {
            id: "rename",
            open: true,
            modal: false,
            agent_forbidden: false,
            fields: object([
                ("mode", Json::Str("inline".into())),
                ("target_index", number(edit.index)),
                ("original_name", Json::Str(sanitize_text(&edit.name))),
                ("draft_text", Json::Str(sanitize_text(&edit.entry.text))),
                ("error", Json::Str(sanitize_text(&edit.error))),
            ]),
            actions: capabilities::RENAME_ACTIONS,
        };
    }
    if shell.rename.bulk.is_some() {
        return SurfaceState {
            id: "rename",
            open: true,
            modal: true,
            agent_forbidden: false,
            fields: object([("mode", Json::Str("bulk".into()))]),
            actions: capabilities::RENAME_ACTIONS,
        };
    }
    SurfaceState::closed("rename", capabilities::RENAME_ACTIONS)
}

pub(super) fn collect_properties(shell: &Shell) -> SurfaceState {
    let Some(open) = shell.properties.as_ref() else {
        return SurfaceState::closed("properties", capabilities::PROPERTIES_ACTIONS);
    };
    let card = open.card.card(&shell.locale.catalog);
    SurfaceState {
        id: "properties",
        open: true,
        modal: true,
        agent_forbidden: false,
        fields: object([
            ("title", Json::Str(sanitize_text(&card.title))),
            ("ready", Json::Bool(open.card.ready())),
        ]),
        actions: capabilities::PROPERTIES_ACTIONS,
    }
}

pub(super) fn collect_trash(shell: &Shell, cx: &App) -> SurfaceState {
    let Some(host) = shell.trash.as_ref() else {
        return SurfaceState::closed("trash", capabilities::TRASH_ACTIONS);
    };
    let pane = host.pane.read(cx);
    let view = pane.view();
    if !view.opened {
        return SurfaceState::closed("trash", capabilities::TRASH_ACTIONS);
    }
    SurfaceState {
        id: "trash",
        open: true,
        modal: false,
        agent_forbidden: false,
        fields: object([
            ("total", number(view.total)),
            ("cursor", number(view.cursor)),
            ("selected_count", number(view.selected_count())),
            (
                "busy",
                Json::Bool(view.operation_active || view.refresh_pending),
            ),
        ]),
        actions: capabilities::TRASH_ACTIONS,
    }
}

pub(super) fn collect_unlock(shell: &Shell, cx: &App) -> SurfaceState {
    let Some(unlock) = shell.rail.as_ref().and_then(|rail| rail.unlock.as_ref()) else {
        return SurfaceState::closed("unlock", capabilities::UNLOCK_ACTIONS);
    };
    let view = unlock.view.read(cx);
    let Some(card) = view.host.open_card() else {
        return SurfaceState::closed("unlock", capabilities::UNLOCK_ACTIONS);
    };
    let phase = match card.phase {
        UnlockPhase::Typing => "typing",
        UnlockPhase::Unlocking => "unlocking",
        UnlockPhase::Wrong => "wrong",
    };
    SurfaceState {
        id: "unlock",
        open: true,
        modal: true,
        agent_forbidden: false,
        fields: object([
            ("device", Json::Str(sanitize_text(&card.device))),
            ("label", Json::Str(sanitize_text(&card.label))),
            ("kind", Json::Str(sanitize_text(&card.crypto))),
            ("phase", Json::Str(phase.into())),
            ("busy", Json::Bool(card.phase == UnlockPhase::Unlocking)),
            ("has_input", Json::Bool(card.field.dots() > 0)),
            ("passphrase", Json::Str(redact_secret("").into())),
        ]),
        actions: capabilities::UNLOCK_ACTIONS,
    }
}

pub(super) fn collect_share(shell: &Shell, cx: &App) -> SurfaceState {
    let Some(network) = shell.rail.as_ref().and_then(|rail| rail.network.as_ref()) else {
        return SurfaceState::closed("share", capabilities::SHARE_ACTIONS);
    };
    let card = network.card.read(cx);
    if !card.model.opened {
        return SurfaceState::closed("share", capabilities::SHARE_ACTIONS);
    }
    SurfaceState {
        id: "share",
        open: true,
        modal: true,
        agent_forbidden: false,
        fields: object([
            ("connecting", Json::Bool(card.model.connecting)),
            ("saving", Json::Bool(card.model.saving)),
            ("password", Json::Str(redact_secret("").into())),
        ]),
        actions: capabilities::SHARE_ACTIONS,
    }
}

pub(super) fn collect_dialogs(shell: &Shell, cx: &App) -> SurfaceState {
    let kind = if shell.plugins.input.is_some() {
        Some("plugin_input")
    } else if shell.open_with.is_some() {
        Some("open_with")
    } else if shell.run_card.is_some() {
        Some("run_card")
    } else if shell.permissions_state(cx).is_some() {
        Some("permissions")
    } else if shell.menu_opened() {
        Some("context_menu")
    } else {
        shell.overlay.as_ref().and_then(|overlay| {
            overlay
                .read(cx)
                .model
                .dialog
                .as_ref()
                .map(|dialog| match dialog {
                    OpsDialog::Collide { .. } => "collide",
                    OpsDialog::Fat { .. } => "fat_rename",
                    OpsDialog::Delete { .. } => "delete_confirm",
                    OpsDialog::CopyTo { .. } => "copy_to",
                    OpsDialog::SendTo { .. } => "send_to",
                    OpsDialog::NewFile { .. } => "new_file",
                    OpsDialog::CancelJob { .. } => "cancel_job",
                })
        })
    };
    let Some(active_modal) = kind else {
        return SurfaceState::closed("dialogs", capabilities::DIALOGS_ACTIONS);
    };
    SurfaceState {
        id: "dialogs",
        open: true,
        modal: true,
        agent_forbidden: false,
        fields: object([("active_modal", Json::Str(active_modal.into()))]),
        actions: capabilities::DIALOGS_ACTIONS,
    }
}
