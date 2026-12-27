// The View and Preview panes, from ui/js/Settings.js viewRows and previewRows, in the 0.4.0 boards' words.
use super::super::combined;
use super::super::rows::{choice, Role, Row};
use super::super::FolderSize;
use super::super::Text;
use super::{at, column_label, drawn_columns, is_true, not_false, number, word, State};
use crate::keys::presentation::key_for;
use crate::ui_logic_drag_drop::FileDragMode;
use crate::ui_logic_plugin_settings::emblems::{stored_max_count, EmblemCorner};

pub fn view_rows(state: &State<'_>) -> Vec<Row> {
    let data = state.data;
    let check = |id: &str, label: &'static str, glyph: &'static str, on: bool| {
        Row::check(id, label, glyph, on)
    };
    let shown = drawn_columns(data)
        .iter()
        .map(|key| column_label(key))
        .collect();
    let limit = number(data, &["columnsLimit"], 3.).to_string();
    let emblem_max = stored_max_count(data).to_string();
    let mut out = vec![
        Row::group("dialogs.output.layout"),
        combined::row(
            data,
            "rememberPerFolder",
            "settings.row.remember_per_folder",
            "folder",
        ),
        choice(
            "density",
            "settings.row.density",
            "list",
            &["tight", "compact", "normal", "comfortable"],
            &[
                "settings.choice.tight",
                "settings.choice.compact",
                "settings.choice.normal",
                "settings.choice.comfortable",
            ],
            word(data, &["density"], "compact"),
        ),
        Row::action(
            "columns",
            "settings.row.columns",
            "columns",
            Text::List(shown),
        ),
        choice(
            "folderSize",
            "settings.row.folder_size",
            "",
            &["size", "items"],
            &["settings.choice.total_size", "settings.choice.item_count"],
            FolderSize::from_settings(data).as_str(),
        ),
        choice(
            "addressBar",
            "settings.row.address_bar",
            "",
            &["path", "breadcrumb"],
            &["settings.choice.path", "settings.choice.breadcrumb"],
            word(data, &["addressBar"], "breadcrumb"),
        ),
        // The window's bar across the whole window above the places, or only above the list beside them as Trash draws
        // it; mixed keeps each as it ships.
        choice(
            "windowBar",
            "settings.row.window_bar",
            "",
            &["mixed", "list", "window"],
            &[
                "settings.choice.bar_mixed",
                "settings.choice.bar_list",
                "settings.choice.bar_window",
            ],
            word(data, &["windowBar"], "mixed"),
        ),
        choice(
            "columnsLimit",
            "settings.row.columns_limit",
            "columns",
            &["2", "3", "4", "5"],
            &[
                "settings.choice.n2",
                "settings.choice.n3",
                "settings.choice.n4",
                "settings.choice.n5",
            ],
            &limit,
        ),
        // 0.4.0: Git status sits before Highlight today's dates and ships off.
        check(
            "showGitStatus",
            "settings.row.show_git_status",
            "folder-git-2",
            is_true(data, &["showGitStatus"]),
        ),
        check(
            "highlightToday",
            "settings.row.highlight_today",
            "history",
            is_true(data, &["highlightToday"]),
        ),
        check(
            "emptyFolderOmi",
            "settings.row.empty_omi",
            "bot",
            is_true(data, &["emptyFolderOmi"]),
        ),
        check(
            "emptyFolderRotate",
            "settings.row.empty_rotate",
            "bot",
            is_true(data, &["emptyFolderRotate"]),
        ),
        choice(
            "emblemCorner",
            "settings.row.emblem_corner",
            "",
            &EmblemCorner::WORDS,
            &[
                "settings.choice.bottom_right",
                "settings.choice.bottom_left",
                "settings.choice.top_right",
                "settings.choice.top_left",
            ],
            EmblemCorner::stored(data).word(),
        ),
        choice(
            "emblemMaxCount",
            "settings.row.emblem_max_count",
            "",
            &["1", "2"],
            &["settings.choice.n1", "settings.choice.n2"],
            &emblem_max,
        ),
        Row::group("settings.group.sorting"),
        choice(
            "sort.key",
            "settings.row.sort_by",
            "sort",
            &["name", "size", "date", "created", "kind"],
            &[
                "settings.column.name",
                "settings.column.size",
                "settings.column.date",
                "settings.column.created",
                "settings.column.kind",
            ],
            word(data, &["sort", "key"], "name"),
        ),
        check(
            "foldersFirst",
            "settings.row.folders_first",
            "folders-first",
            not_false(data, &["foldersFirst"]),
        ),
        Row {
            caption: Text::Key("settings.caption.group_by_kind"),
            ..check(
                "groupByKind",
                "settings.row.group_by_kind",
                "grid",
                is_true(data, &["groupByKind"]),
            )
        },
        combined::row(data, "hiddenFiles", "keys.toggleHidden", "eye"),
        Row::group("settings.group.navigation"),
        combined::row(
            data,
            "wrapCursor",
            "settings.row.wrap_cursor",
            "move-horizontal",
        ),
        Row {
            caption: Text::Key("settings.caption.escape_up"),
            ..check(
                "escapeUp",
                "settings.row.escape_up",
                "",
                is_true(data, &["escapeUp"]),
            )
        },
        check(
            "scrollKeepsCursor",
            "settings.row.scroll_keeps_cursor",
            "",
            is_true(data, &["scrollKeepsCursor"]),
        ),
        Row::group("settings.group.opening"),
        choice(
            "startIn",
            "settings.row.start_in",
            "house",
            &["home", "last", "folder"],
            &[
                "settings.choice.home",
                "settings.choice.last",
                "settings.choice.chosen",
            ],
            word(data, &["startIn"], "home"),
        ),
        Row::action(
            "startFolder",
            "settings.row.start_folder",
            "folder",
            match word(data, &["startFolder"], "") {
                "" => Text::Key("settings.row.use_this_folder"),
                path => Text::data(path),
            },
        ),
        choice(
            "newTab",
            "settings.row.new_tab",
            "columns",
            &["current", "home", "start"],
            &[
                "settings.choice.current_folder",
                "settings.choice.home",
                "settings.choice.start_folder",
            ],
            word(data, &["newTab"], "current"),
        ),
        choice(
            "openMode",
            "settings.row.open_mode",
            "pointer",
            &["double", "single"],
            &[
                "settings.choice.double_click",
                "settings.choice.single_click",
            ],
            word(data, &["openMode"], "double"),
        ),
        choice(
            "fileDragMode",
            "settings.row.file_drag",
            "",
            &FileDragMode::WORDS,
            &[
                "settings.choice.drag_normal",
                "settings.choice.drag_modifier",
                "settings.choice.drag_disabled",
            ],
            FileDragMode::stored(data).word(),
        ),
        check(
            "openFoldersWhileDragging",
            "settings.row.open_while_dragging",
            "",
            is_true(data, &["openFoldersWhileDragging"]),
        ),
        check(
            "outline",
            "settings.row.outline",
            "",
            not_false(data, &["outline"]),
        ),
        check(
            "extractOnOpen",
            "settings.row.extract_on_open",
            "",
            not_false(data, &["extractOnOpen"]),
        ),
        match &state.save_error {
            Some(error) => Row {
                footer: true,
                role: Role::Error,
                ..Row::hint(error.clone())
            },
            None => Row {
                footer: true,
                ..Row::hint(Text::Key("settings.footer.saved"))
            },
        },
    ];
    // Tabs040 callout 2: the board's own sentence, under the control it explains and only there.
    if word(data, &["startIn"], "home") == "last" {
        let at = out
            .iter()
            .position(|row| row.id == "startIn")
            .map_or(out.len(), |i| i + 1);
        out.insert(at, Row::hint(Text::Key("settings.hint.last_folder_tabs")));
    }
    out
}

pub fn preview_rows(state: &State<'_>) -> Vec<Row> {
    let data = state.data;
    let p = |key: &'static str| ["preview", key];
    let column = not_false(data, &p("column"));
    let list = is_true(data, &p("list"));
    let grid = is_true(data, &p("grid"));
    let thumbs_on = word(data, &p("thumbnails"), "media") != "off";
    let quick_look_expanded = is_true(data, &p("quickLookExpanded"));
    let load = Row {
        // Load applies only when at least one preview pane is enabled.
        available: column || list || grid,
        ..choice(
            "preview.loadOn",
            "settings.row.load",
            "eye",
            &["automatic", "manual"],
            &["settings.choice.automatic", "settings.choice.manual"],
            word(data, &p("loadOn"), "automatic"),
        )
    };
    let mut out = vec![
        Row::group("settings.group.preview_column"),
        Row::check(
            "preview.column",
            "settings.row.preview_column",
            "columns",
            column,
        ),
        Row::check("preview.list", "settings.row.preview_list", "preview", list),
        Row::check("preview.grid", "settings.row.preview_grid", "preview", grid),
        load,
    ];
    // A hint sits under the control it explains; none when the preset binds no key to name.
    let manual = at(data, &p("loadOn")).and_then(|v| v.as_str()) == Some("manual");
    out.extend(load_hint(manual, key_for(state.preset, "loadPreview")));
    out.extend([
        Row::group("settings.group.thumbnails"),
        choice(
            "preview.thumbnails",
            "settings.row.thumbnails",
            "image",
            &["off", "images", "media"],
            &[
                "settings.choice.off",
                "settings.choice.images",
                "settings.choice.everything",
            ],
            word(data, &p("thumbnails"), "media"),
        ),
        Row::hint(Text::Key("settings.hint.thumbs_kept")),
        choice(
            "preview.thumbSize",
            "settings.row.thumb_size",
            "maximize",
            &["small", "medium", "large", "xlarge", "huge", "largest"],
            &[
                "settings.choice.small",
                "settings.choice.medium",
                "settings.choice.large",
                "settings.choice.xlarge",
                "settings.choice.huge",
                "settings.choice.largest",
            ],
            word(data, &p("thumbSize"), "medium"),
        ),
        Row {
            available: thumbs_on,
            ..combined::row(
                data,
                "preview.externalThumbnails",
                "settings.row.external_thumbnails",
                "drive",
            )
        },
        Row::group("settings.group.quick_look"),
        Row::check(
            "preview.quickLookExpanded",
            "settings.row.quick_look_expanded",
            "maximize",
            quick_look_expanded,
        ),
        Row::check(
            "preview.nameBar",
            "settings.row.preview_name_bar",
            "preview",
            is_true(data, &p("nameBar")),
        ),
    ]);
    out
}

// Load's sentence: what automatic follows, or the key that loads, left out while the preset binds none.
pub(super) fn load_hint(manual: bool, key: String) -> Option<Row> {
    if !manual {
        Some(Row::hint(Text::Key("settings.hint.automatic_load")))
    } else if key.is_empty() {
        None
    } else {
        Some(Row::hint(Text::args(
            "settings.hint.load_key",
            vec![Text::Keycap(key)],
        )))
    }
}

#[cfg(test)]
#[path = "pages_view_tests.rs"]
mod tests;
