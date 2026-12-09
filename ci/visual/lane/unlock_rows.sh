# shellcheck shell=bash
# Unlock card after a refused try and under a held eye (board unlock), and the FileVault row (0404-filevault-a and states).
CASES+=("dialog-unlock-backspace 1100x700 surface:UnlockDialog"
        "dialog-unlock-eye 1100x700 surface:UnlockDialog"
        "rail-filevault 1100x700"
        "rail-filevault-click 1100x700"
        "rail-filevault-enter 1100x700"
        "rail-filevault-right 1100x700")

# A udisksctl on PATH that refuses every passphrase for /dev/sdb1 as the daemon does.
unlock_refusing_bin() {
    local bin
    bin=$(mktemp -d "${TMPDIR:-/tmp}/visual-unlock-refusing.XXXXXX") || return 1
    printf '%s\n' '#!/bin/bash' \
        'if [[ $# != 5 || $1 != unlock || $2 != --block-device || $3 != /dev/sdb1 || $4 != --key-file || $5 != /dev/stdin ]]; then' \
        "    printf '%s\\n' 'udisksctl unlock fixture: unexpected arguments' >&2" \
        '    exit 3' \
        'fi' \
        'cat > /dev/null' \
        "printf '%s\\n' 'GDBus.Error:org.freedesktop.UDisks2.Error.Failed: No key available with this passphrase.' >&2" \
        'exit 1' > "$bin/udisksctl" || return 1
    chmod 700 "$bin/udisksctl" || return 1
    printf '%s\n' "$bin"
}

# Backspace after a refused try clears every held dot, the error frame and the sentence.
case_dialog_unlock_backspace() {
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    local bin
    bin=$(unlock_refusing_bin) || return 1
    PATH="$bin:$PATH" unlock_launch || return 1
    wait_ipc_has unlockState '"opened":true' || return 1
    key hunter2
    key -k Return
    wait_ipc_has unlockState 'That passphrase did not work.' || return 1
    key -k BackSpace
    wait_ipc_has unlockState '"masked":false' || return 1
    wait_ipc_has unlockState '"noteIsError":false' || return 1
    ipc unlockState >> "$case_notes" || return 1
    snap
}

# A left press held on the eye shows the typed text until the release.
case_dialog_unlock_eye() {
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    local eye at ax ay ex ey rc=0
    local -r left_down=0x40 left_up=0x80
    unlock_launch || return 1
    wait_ipc_has unlockState '"opened":true' || return 1
    key hunter2
    # Sample unlockState: {"opened":true,"eye":"630.5 315.5"}.
    eye=$(ipc unlockState | jq -er .eye) || { state_failure "unlockState names no eye"; return 1; }
    # Sample win_json: {"at":[210,80]}.
    at=$(win_json | jq -er '.at | arrays | select(length == 2 and all(.[]; type == "number")) | @tsv') || return 1
    # Sample window origin: 210<TAB>80.
    read -r ax ay <<< "$at"
    # Sample eye centre: 630.5 315.5.
    read -r ex ey <<< "$eye"
    omarchy-drive move $((ax + ${ex%.*})) $((ay + ${ey%.*})) > /dev/null || return 1
    ydotool click "$left_down" > /dev/null 2>&1 || { state_failure "eye press failed"; return 1; }
    wait_ipc_has unlockState '"revealed":true' || rc=1
    [ "$rc" = 0 ] && { snap || rc=1; }
    ydotool click "$left_up" > /dev/null 2>&1 || rc=1
    wait_ipc_has unlockState '"revealed":false' || rc=1
    return "$rc"
}

# An lsblk on PATH that adds a USB drive holding a FileVault partition, Backup, and a LUKS one, Archive.
make_filevault_drive() {
    local shim
    shim=$(mktemp -d "${TMPDIR:-/tmp}/vshim-filevault.XXXXXX") || return 1
    printf '%s\n' '#!/bin/bash' \
        'case " $* " in *" --json "*) ;; *) exec /usr/bin/lsblk "$@" ;; esac' \
        'out=$(/usr/bin/lsblk "$@") || exit $?' \
        "jq '.blockdevices += [{\"name\":\"sdy\",\"path\":\"/dev/sdy\",\"type\":\"disk\",\"model\":\"Portable SSD\",\"rm\":true,\"tran\":\"usb\",\"size\":128000000000,\"mountpoints\":[null],\"children\":[{\"name\":\"sdy1\",\"path\":\"/dev/sdy1\",\"type\":\"part\",\"label\":\"Backup\",\"fstype\":\"cs_fvault2\",\"fsver\":\"1\",\"rm\":true,\"size\":64000000000,\"mountpoints\":[null]},{\"name\":\"sdy2\",\"path\":\"/dev/sdy2\",\"type\":\"part\",\"label\":\"Archive\",\"fstype\":\"crypto_LUKS\",\"fsver\":\"2\",\"rm\":true,\"size\":64000000000,\"mountpoints\":[null]}]}]' <<< \"\$out\"" \
        > "$shim/lsblk" || return 1
    chmod 700 "$shim/lsblk" || return 1
    printf '%s\n' "$shim"
}

filevault_launch() {
    local shim attempt
    local -r poll_attempts=60 poll_interval=0.1
    shim=$(make_filevault_drive) || return 1
    PATH=$shim:$PATH launch list "$W" || return 1
    for ((attempt = 0; attempt < poll_attempts; attempt++)); do
        # Sample railEntries: [{"label":"Backup","locked":true}].
        ipc railEntries | jq -e 'any(.[]; .label == "Backup" and .locked == true)' > /dev/null 2>&1 && return 0
        sleep "$poll_interval"
    done
    state_failure "the FileVault row never arrived locked"
}

filevault_said() {
    wait_ipc_has lastMessage 'Flea cannot unlock FileVault, so open Backup on a Mac.' || return 1
    wait_ipc contextMenuVisible false || return 1
    wait_ipc_has unlockState '"opened":false' || return 1
    ipc lastMessage >> "$case_notes"
}

case_rail_filevault() (
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    filevault_launch || return 1
    snap
)

case_rail_filevault_click() (
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    filevault_launch || return 1
    click_at "$(ipc railRowCentre "$(($(rail_cursor_index Backup) - 1))")" || return 1
    filevault_said || return 1
    snap
)

case_rail_filevault_enter() (
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    filevault_launch || return 1
    rail_cursor_to Backup || return 1
    key -k Return
    filevault_said || return 1
    snap
)

case_rail_filevault_right() (
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    filevault_launch || return 1
    click_at "$(ipc railRowCentre "$(($(rail_cursor_index Backup) - 1))")" right || return 1
    filevault_said || return 1
    snap
)
