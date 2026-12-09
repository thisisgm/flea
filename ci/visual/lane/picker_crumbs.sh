# shellcheck shell=bash
# Board 0402-picker-crumbs: a parent crumb hovered in Open and Save (lit only with Highlight on hover), and clicked.
CASES+=("picker-crumb-hover 1100x700 surface:PickerWindow"
        "picker-crumb-hover-off 1100x700 surface:PickerWindow"
        "picker-save-crumb-hover 1100x700 surface:PickerWindow"
        "picker-crumb-click 1100x700 surface:PickerWindow")

# The parent nearest the leaf: fleapicker.crumbCentre answers "" past the last crumb, so the leaf is the last index that answers.
picker_parent_centre() {
    local i at last="" parent="" crumb_cap=32
    for ((i = 0; i <= crumb_cap; i++)); do
        at=$(picker_ipc crumbCentre "$i")
        [ -n "$at" ] || break
        parent=$last last=$at
    done
    [ "$i" -le "$crumb_cap" ] || { state_failure "more than $crumb_cap crumbs drawn"; return 1; }
    [ -n "$parent" ] || { state_failure "no parent crumb drawn"; return 1; }
    printf '%s\n' "$parent"
}

picker_crumbs() (
    local mode=$1 hover=$2 at rc=0
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    if [ "$mode" = save ]; then
        # picker_save_start reads its state from this directory and takes no PICKER_STATE.
        mkdir -p "/tmp/vstate/$case_name" || return 1
        XDG_STATE_HOME=/tmp/vstate/$case_name "$flea_bin" --ui-state "{\"highlightHover\":$hover}" > /dev/null 2>> "$case_notes" || return 1
        picker_save_start "$W" || return 1
    else
        PICKER_STATE="{\"highlightHover\":$hover}" picker_start "$W" || return 1
    fi
    wait_picker ready true || return 1
    wait_picker state ready || return 1
    size_window 1100 700 || return 1
    at=$(picker_parent_centre) || return 1
    if [ "$mode" = click ]; then
        click_at "$at" || return 1
        wait_picker path "${W%/*}" || return 1
        wait_picker state ready || return 1
        snap || rc=1
    else
        hover_rest_shot "$at" || rc=1
    fi
    picker_stop
    return "$rc"
)
case_picker_crumb_hover() { picker_crumbs open true; }
case_picker_crumb_hover_off() { picker_crumbs open false; }
case_picker_save_crumb_hover() { picker_crumbs save true; }
case_picker_crumb_click() { picker_crumbs click false; }
