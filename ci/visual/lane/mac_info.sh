# shellcheck shell=bash
# Boards 0404-mac-info-a and 0404-folder-space-wording-a: the Mac preset's Ctrl+I opens Properties, and the sheet names it Properties.
CASES+=("mac-info-ctrl-i 1100x700 surface:MenuDialog key:properties"
        "keymap-mac-properties 1100x700 surface:KeymapSheet key:properties")

MAC_KEYS=',"keys":"mac"'

case_mac_info_ctrl_i() (
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    LAUNCH_STATE=$MAC_KEYS launch list "$W" || return 1
    cursor_to notes.txt || return 1
    key -M ctrl i -m ctrl || return 1
    wait_ipc_has menuDialogState '"action":"properties"' || return 1
    # The card's entrance settles before the shot.
    sleep 0.8
    snap
)

case_keymap_mac_properties() (
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    LAUNCH_STATE=$MAC_KEYS launch list "$W" || return 1
    key '?'
    wait_ipc keymapSheetOpen true || return 1
    key ctrl-i
    wait_ipc keymapQuery ctrl-i || return 1
    wait_ipc_has keymapSheetResults 'Properties' || return 1
    sleep 0.5
    snap
)
