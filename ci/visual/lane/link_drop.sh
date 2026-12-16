# shellcheck shell=bash
# FX-DROPTARGET (0.4.3): a file held over a link to a folder lights that row and names it, as a folder row does.
CASES+=("link-row-lit 1100x700 view:list")

# Prints the listing index of the drawn row called NAME.
link_row_index() {
    local name=$1 total index
    total=$(ipc drawnCount) && [[ $total =~ ^[1-9][0-9]*$ ]] ||
        { state_failure "ipc drawnCount answered '$total'"; return 1; }
    for index in $(seq 0 $((total - 1))); do
        [ "$(ipc visibleRowName "$index")" != "$name" ] || { echo "$index"; return 0; }
    done
    state_failure "the link row fixture draws no row $name"
    return 1
}

# Points at the centre of the row called NAME, with the relative motion Qt and GPUI hear.
link_row_point() {
    local index at
    index=$(link_row_index "$1") || return 1
    at=$(ipc rowCentre "$index") && [ -n "$at" ] ||
        { state_failure "ipc rowCentre $index answered '$at'"; return 1; }
    kdcap_point "$at"
}

case_link_row_lit() (
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    local root=$C/link-row/files status press_settle_s=0.3
    mkdir -p "$root" || return 1
    : > "$root/.flea-test-sandbox" || return 1
    printf 'Held over the link\n' > "$root/drop.txt" || return 1
    ln -s "$W/Docs" "$root/Shelf" || return 1
    touch -d "$STAMP" "$root/drop.txt" && touch -h -d "$STAMP" "$root/Shelf" || return 1
    LAUNCH_STATE=',"highlightHover":false' launch list "$root" || return 1
    size_window 1100 700 || return 1
    wait_ipc total 2 || return 1
    link_row_point drop.txt || return 1
    ydotool click "$BUTTON_DOWN" > /dev/null 2>&1 || { state_failure "ydotool press on drop.txt failed"; return 1; }
    sleep "$press_settle_s"
    link_row_point Shelf || { release_drag; return 1; }
    wait_ipc statusPrimary "Move 1 item to Shelf · ctrl copies, shift moves" || { release_drag; return 1; }
    kdcap_shot
    status=$?
    release_drag
    return "$status"
)
