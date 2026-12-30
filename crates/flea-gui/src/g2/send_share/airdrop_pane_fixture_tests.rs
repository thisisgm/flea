use super::*;

pub(super) fn fixture(cx: &mut TestAppContext, tag: &str) -> (PathBuf, Windows) {
    cx.scheduler().allow_parking();
    let (root, windows) = two_windows(cx, tag);
    let script = format!(
        r#"#!/bin/sh
root='{root}'
echo "$*" >> "$root/argv.log"
wait_for_release() {{
    for i in $(seq 1 300); do
        [ -e "$root/$1" ] || break
        sleep 0.01
    done
}}
receiver_exiting() {{
    [ -e "$root/hold-stop" ] ||
        {{ [ -e "$root/radio-exiting" ] && [ -e "$root/hold-radio-exit" ]; }}
}}
live_status() {{
    printf '{{"event":"status","receiving":true,"audience":"everyone","dir":"%s","configured_dir":"%s"}}\n' "${{2:-$root/old}}" "$1"
}}
saved_status() {{
    dir=$(cat "$root/folder")
    if receiver_exiting; then
        live_status "$dir"
    else
        printf '{{"event":"status","receiving":false,"dir":"%s","configured_dir":"%s"}}\n' "$dir" "$dir"
    fi
}}
case "$1 $2" in
    'status --receiver-only')
        saved=$(cat "$root/folder")
        reply=$(printf '{{"event":"status","receiving":false,"configured_dir":"%s"}}' "$saved")
        if receiver_exiting; then
            reply=$(live_status "$root/old")
            touch "$root/probe-sampled"
        elif [ -e "$root/hold-retry" ] && [ -e "$root/probe-sampled" ]; then
            touch "$root/retry-sampled"
            wait_for_release hold-retry
        fi
        wait_for_release hold
        printf '%s\n' "$reply"
        echo replied >> "$root/probe-replied" ;;
    'status --json')
        if [ -e "$root/hold-status" ]; then
            reply=$(live_status "$(cat "$root/folder")")
            touch "$root/status-held"
            wait_for_release hold-status
            printf '%s\n' "$reply"
        elif [ -e "$root/hold-split-status" ]; then
            saved=$(cat "$root/folder")
            printf '%s\n' "$saved" > "$root/split-status-held"
            wait_for_release hold-split-status
            live_status "$saved" "$(sed -n '5p' "$root/machine/airdrop.state")"
        else
            if [ -e "$root/hold-fresh-status" ]; then
                touch "$root/fresh-status-held"
                wait_for_release hold-fresh-status
            fi
            saved_status
        fi ;;
    'config set')
        if [ "$3" = "--dir" ]; then
            printf '%s\n' "$4" > "$root/folder"
        fi
        if [ "$4" = "$root/new" ] && [ -e "$root/hold-config" ]; then
            reply=$(live_status "$4")
            touch "$root/config-held"
            wait_for_release hold-config
            printf '%s\n' "$reply"
            touch "$root/config-replied"
        else
            saved_status
        fi ;;
    'doctor --json')
        echo '{{"event":"doctor","ready":true,"hardware":true,"status":"tested","device":"8086:2725","missing":[]}}' ;;
    'radio up')
        if [ -e "$root/hold-radio-exit" ]; then
            sleep 20 >/dev/null 2>&1 &
            child=$!
            trap 'kill "$child"; touch "$root/radio-exiting"; wait_for_release hold-radio-exit; exit 0' TERM
            echo '{{"event":"ready","interface":"awdl0"}}'
            wait "$child"
            exit 0
        fi
        echo '{{"event":"ready","interface":"awdl0"}}'
        exec sleep 20 ;;
    'receive --json') exec sleep 20 ;;
    'receive stop')
        wait_for_release hold-stop
        echo '{{"event":"receiver_state","state":"stopped"}}' ;;
    *) saved_status ;;
esac
"#,
        root = root.display(),
    );
    fs::write(root.join("flea-airdrop"), script).unwrap();
    fs::write(
        root.join("folder"),
        root.join("old").as_os_str().as_encoded_bytes(),
    )
    .unwrap();
    (root, windows)
}
