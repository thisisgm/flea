# shellcheck shell=bash
# Settings > Display's Animations row: stored off, and greyed with its hint while Hyprland's animations are off.
CASES+=("settings-display-animations-off 1100x700 surface:SettingsPanel"
        "settings-display-hyprland-still 1100x700 surface:SettingsPanel")

case_settings_display_animations_off() (
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    LAUNCH_STATE=',"display":{"animations":false}' settings_section display
)

# A hyprctl in front of the real one answers animations:enabled as off; every other call reaches Hyprland unchanged.
case_settings_display_hyprland_still() (
    [ "$VISUAL_FRONTEND" = gpui ] || return 77
    local bin=$C/motion/bin real
    real=$(command -v hyprctl) || return 77
    mkdir -p "$bin" || return 1
    printf '%s\n' '#!/bin/sh' 'case "$*" in' \
        '"getoption animations:enabled -j") echo "{\"option\": \"animations:enabled\", \"bool\": false, \"set\": true}" ;;' \
        "*) exec '$real' \"\$@\" ;;" 'esac' > "$bin/hyprctl" || return 1
    chmod +x "$bin/hyprctl" || return 1
    export PATH="$bin:$PATH"
    settings_section display
)
