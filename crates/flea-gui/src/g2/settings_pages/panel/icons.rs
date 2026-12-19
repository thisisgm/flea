use flea::{
    jsondoc::Json,
    ui_logic_settings_pages::{
        pages,
        rows::{choice, Row},
        Text,
    },
};

pub(super) fn rows(data: &Json, packs: &[(String, String)]) -> [Row; 5] {
    let selected = pages::at(data, &["display", "iconPack"])
        .and_then(Json::as_str)
        .unwrap_or("");
    let mut pack = choice(
        "display.iconPack",
        "settings.row.icon_pack",
        "icon-pack",
        &["", "system"],
        &[
            "settings.choice.icons_builtin",
            "settings.choice.icons_system",
        ],
        "",
    );
    for (id, label) in packs {
        pack.values.push(id.clone());
        pack.labels.push(Text::data(label));
    }
    if let Some(index) = pack.values.iter().position(|id| id == selected) {
        pack.selected = selected.to_owned();
        pack.value = pack.labels[index].clone();
    }
    [
        Row::group("settings.group.icons"),
        pack,
        Row::check(
            "display.customIcons",
            "settings.row.custom_icons",
            "folder-icon",
            pages::is_true(data, &["display", "customIcons"]),
        ),
        Row::check(
            "langMarks",
            "settings.row.lang_marks",
            "code",
            pages::at(data, &["langMarks"]).and_then(Json::as_bool) != Some(false),
        ),
        Row::action(
            "openIconsFolder",
            "settings.row.open_icons_folder",
            "open-icon-folder",
            Text::Empty,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use flea::ui_logic_settings_pages::edit::{activate, step, Edit};

    #[test]
    fn settings_display_icons_can_turn_off_code_icons() {
        let data = flea::uischema::defaults();
        let rows = rows(&data, &[]);
        let marks = rows.iter().find(|row| row.id == "langMarks").unwrap();
        assert!(marks.on);
        assert_eq!(
            activate("display", marks, &data, 14),
            Edit::Patch(flea::ui_logic_settings_pages::edit::setting(
                "langMarks",
                Json::Bool(false)
            ))
        );
    }

    #[test]
    fn display_cycles_installed_packs_and_defaults_to_builtin_and_custom_off() {
        let empty = Json::Null;
        let rows = rows(&empty, &[("custom".into(), "Custom".into())]);
        assert_eq!(rows[1].selected, "");
        assert_eq!(rows[1].values, ["", "system", "custom"]);
        assert!(!rows[2].on);
        assert_eq!(
            step(&rows[1], &empty, 14, -1),
            Edit::Patch(flea::ui_logic_settings_pages::edit::setting(
                "display.iconPack",
                Json::Str("custom".into())
            ))
        );
    }
}
