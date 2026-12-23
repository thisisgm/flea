#!/bin/bash
# Sourced by tests/modes.sh.

# --version answers before any other mode, prints bare, and agrees with the crate it was built
# from, so a stale binary beside a bumped Cargo.toml cannot report the new number.
want=$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)
out=$($BIN --version 2>&1 </dev/null); rc=$?
check "--version exits 0" "0" "$rc"
check "--version prints the crate version" "$want" "$out"
# Trailing arguments are a usage error, the shape --default and --picker already take: a mode that
# ignored them would answer for a command line nobody wrote. It is still read before every other
# mode, so the refusal is what a second flag gets rather than that flag's own behaviour.
out=$($BIN --version --gui 2>&1 >/dev/null </dev/null); rc=$?
check "--version with a trailing flag is a usage error" "2" "$rc"
check "--version with a trailing flag says it takes nothing" "1" "$(echo "$out" | grep -c 'version takes nothing')"
out=$(env -u WAYLAND_DISPLAY -u DISPLAY $BIN --gui --version 2>&1 >/dev/null </dev/null); rc=$?
check "--version after another flag is refused too" "2" "$rc"
check "--version is still read before the other modes" "1" "$(echo "$out" | grep -c 'version takes nothing')"

# --pick refuses before any window and writes no reply, and an exported-but-empty request is absent
# the way an empty display is: a wrapper's unset variable must not open a chooser with no request.
D="$FIXTURE_ROOT/flea-pick-test-$$"
sandbox_make "$D"
out=$(env -u FLEA_PICKER $BIN --pick "$D/reply.json" 2>&1 </dev/null); rc=$?
check "--pick with no request refuses" "2" "$rc"
check "--pick with no request names FLEA_PICKER" "1" "$(echo "$out" | grep -c 'needs FLEA_PICKER')"
out=$(env FLEA_PICKER= $BIN --pick "$D/reply.json" 2>&1 </dev/null); rc=$?
check "--pick with an empty request refuses" "2" "$rc"
check "--pick with an empty request gives the same sentence" "1" "$(echo "$out" | grep -c 'needs FLEA_PICKER')"
# The request guard is read before the display one, so a headless run cannot pass this case by
# refusing for the other reason: with a display, that is the branch that would open a window.
check "--pick with an empty request refuses on the request, not the display" "0" "$(echo "$out" | grep -c 'no graphical session')"
check "a refused pick wrote no reply file" "0" "$(ls -A "$D" | grep -c '^reply.json$')"
sandbox_remove "$D"

# No tty on either handle and no display: it must refuse, not guess.
out=$(env -u WAYLAND_DISPLAY -u DISPLAY $BIN --gui 2>&1 </dev/null)
check "no display refuses" "1" "$(echo "$out" | grep -c 'no graphical session')"

# An exported-but-empty display is absent and must not reach qs.
out=$(env WAYLAND_DISPLAY= DISPLAY= PATH=/nonexistent-flea-test-path $BIN --gui 2>&1 </dev/null)
check "an empty display refuses" "1" "$(echo "$out" | grep -c 'no graphical session')"
out=$(env -u DISPLAY WAYLAND_DISPLAY= PATH=/nonexistent-flea-test-path $BIN --gui 2>&1 </dev/null)
check "an empty WAYLAND_DISPLAY alone refuses" "1" "$(echo "$out" | grep -c 'no graphical session')"
out=$(env -u WAYLAND_DISPLAY DISPLAY= PATH=/nonexistent-flea-test-path $BIN --gui 2>&1 </dev/null)
check "an empty DISPLAY alone refuses" "1" "$(echo "$out" | grep -c 'no graphical session')"

# Each display variable independently permits launch, and an empty peer must not mask it.
out=$(env -u DISPLAY WAYLAND_DISPLAY=flea-modes-test-display PATH=/nonexistent-flea-test-path $BIN --gui 2>&1 </dev/null)
check "a non-empty WAYLAND_DISPLAY is accepted" "1" "$(echo "$out" | grep -c 'the window could not start')"
out=$(env -u WAYLAND_DISPLAY DISPLAY=:99 PATH=/nonexistent-flea-test-path $BIN --gui 2>&1 </dev/null)
check "a non-empty DISPLAY is accepted" "1" "$(echo "$out" | grep -c 'the window could not start')"
out=$(env WAYLAND_DISPLAY= DISPLAY=:99 PATH=/nonexistent-flea-test-path $BIN --gui 2>&1 </dev/null)
check "an empty WAYLAND_DISPLAY does not mask DISPLAY" "1" "$(echo "$out" | grep -c 'the window could not start')"
out=$(env WAYLAND_DISPLAY=flea-modes-test-display DISPLAY= PATH=/nonexistent-flea-test-path $BIN --gui 2>&1 </dev/null)
check "an empty DISPLAY does not mask WAYLAND_DISPLAY" "1" "$(echo "$out" | grep -c 'the window could not start')"
out=$(env WAYLAND_DISPLAY=flea-modes-test-display DISPLAY=:99 PATH=/nonexistent-flea-test-path $BIN --gui 2>&1 </dev/null)
check "two non-empty displays are accepted" "1" "$(echo "$out" | grep -c 'the window could not start')"

# A flea-gui found neither beside flea nor on PATH is a broken install, so the error names the binary and its cause.
out=$(env WAYLAND_DISPLAY=flea-modes-test-display PATH=/nonexistent-flea-test-path $BIN --gui 2>&1 </dev/null)
check "missing GPUI binary is named" "1" "$(echo "$out" | grep -c 'the window could not start')"
check "missing GPUI binary carries its cause" "1" "$(echo "$out" | grep -c 'os error')"

# With no flag and no tty the default must be the window branch, which is what a .desktop launch takes.
out=$(env -u WAYLAND_DISPLAY -u DISPLAY $BIN . 2>&1 </dev/null)
check "no flag defaults to the window" "1" "$(echo "$out" | grep -c 'no graphical session')"

# A shell PTY proves bare flea still means the product that exists, not the reserved terminal interface.
out=$(env -u WAYLAND_DISPLAY -u DISPLAY script -qec "$BIN ." /dev/null 2>&1)
check "no flag at a terminal defaults to the window" "1" "$(echo "$out" | grep -c 'no graphical session')"

# --tui with no tty must refuse rather than write escape codes into a pipe.
out=$($BIN --tui 2>&1 </dev/null | cat)
check "--tui without a tty refuses" "1" "$(echo "$out" | grep -c 'needs a terminal')"

# Flags that cannot be used together are a usage error; the message is checked too, see AGENTS.md Modes.
out=$($BIN --tui --gui 2>&1 >/dev/null </dev/null)
rc=$?
check "--tui --gui is a usage error" "2" "$rc"
check "--tui --gui names the conflict" "1" "$(echo "$out" | grep -c 'cannot be used together')"

# The prctl and renderer choice have to survive exec, so a stub qs reports the launched child.
D="$FIXTURE_ROOT/flea-thp-test-$$"
sandbox_make "$D"
# One stub reports everything the launch has to carry across exec, huge pages and target included.
cat > "$D/flea-gui" <<'STUB'
#!/bin/sh
grep -i "^THP_enabled" /proc/self/status
printf 'FLEA_BIN %s\n' "$FLEA_BIN"
printf 'RENDERER %s\n' "$QSG_RHI_BACKEND"
printf 'AUTOMATIC %s\n' "${FLEA_RENDERER_AUTOMATIC-unset}"
printf 'ICD %s\n' "${VK_ICD_FILENAMES-unset}"
printf 'DRIVER_FILES %s\n' "${VK_DRIVER_FILES-unset}"
printf 'ARGV %s\n' "$*"
printf 'FLEA_PATH %s\n' "${FLEA_PATH-unset}"
printf 'FLEA_SELECT %s\n' "${FLEA_SELECT-unset}"
printf 'PLATFORM_THEME %s\n' "${QT_QPA_PLATFORMTHEME-unset}"
printf 'PREFETCH %s\n' "${FLEA_PREFETCH-unset}"
printf 'PREFETCH_SHELL %s %s\n' "${FLEA_PREFETCH_SHELL-unset}" "$$"
printf 'ICON_THEME %s\n' "${QS_ICON_THEME-unset}"
printf 'THEME_MARKER %s\n' "${FLEA_QT_THEME-unset}"
printf 'DRIVERS_DISABLE %s\n' "${VK_LOADER_DRIVERS_DISABLE-unset}"
printf 'DISABLE_MARKER %s\n' "${FLEA_VK_DISABLE-unset}"
STUB
chmod +x "$D/flea-gui"
out=$(env FLEA_BIN=stale FLEA_UI="$UI_REAL" WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
check "the launched shell has transparent huge pages off" "1" \
  "$(echo "$out" | grep -c 'THP_enabled:[[:space:]]*0')"
check "the launched shell reported its THP state at all" "1" "$(echo "$out" | grep -c 'THP_enabled')"
# GPUI opens its own window, so the default launch hands the binary no QML entry.
check "the default launch targets GPUI without a QML entry" "ARGV " "$(echo "$out" | grep '^ARGV ')"
# 24003ab made an explicit FLEA_BIN the operator's choice, the rule FLEA_UI and QSG_RHI_BACKEND
# already follow, and this check was left asserting the behaviour that commit replaced. The launch
# above sets one deliberately, so the operator's own value is what must reach the shell; the unset
# case further down is the one that derives the running binary.
check "an explicit FLEA_BIN is the operator's, and reaches the shell" "FLEA_BIN stale" \
  "$(echo "$out" | grep '^FLEA_BIN ')"
check "GPUI chooses its own renderer" "1" "$(echo "$out" | grep -c '^RENDERER $')"
check "GPUI inherits no QML retry" "1" "$(echo "$out" | grep -c '^AUTOMATIC unset$')"
# Which drivers are excluded depends on this box's GPUs, but the marker always names the exact filter Flea wrote.
disabled=$(echo "$out" | sed -n 's/^DRIVERS_DISABLE //p')
check "a driver exclusion and its marker travel together" "$disabled" "$(echo "$out" | sed -n 's/^DISABLE_MARKER //p')"
out=$(env VK_ICD_FILENAMES=/tmp/flea-operator-icd.json WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
check "an explicit ICD list is preserved" "1" "$(echo "$out" | grep -c '^ICD /tmp/flea-operator-icd.json$')"
out=$(env VK_DRIVER_FILES=/tmp/flea-operator-driver.json WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
check "an explicit driver file list is preserved" "1" "$(echo "$out" | grep -c '^DRIVER_FILES /tmp/flea-operator-driver.json$')"
check "and an explicit driver file list excludes no driver" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE unset$')"
# The loader's own filter is the operator's too, and Flea neither replaces it nor marks it as its own.
out=$(env VK_LOADER_DRIVERS_DISABLE=flea-operator_icd.json WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
check "an operator's own driver filter is preserved" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE flea-operator_icd.json$')"
check "and it is not marked as Flea's" "1" "$(echo "$out" | grep -c '^DISABLE_MARKER unset$')"
# The system roots src/icdexclude.rs searches beyond XDG_*: a loader settings file there excludes nothing on its own.
system_settings=""
for root in /etc/xdg /etc /usr/local/share /usr/share; do
  [ -e "$root/vulkan/loader_settings.d/vk_loader_settings.json" ] && system_settings="$root"
done
# The planted-settings run below inherits HOME and the XDG home and data variables, so those roots count too; its XDG_CONFIG_DIRS is the planted one.
settings_roots=("${XDG_CONFIG_HOME:-${HOME:+$HOME/.config}}" "${XDG_DATA_HOME:-${HOME:+$HOME/.local/share}}")
IFS=: read -r -a data_dirs <<<"${XDG_DATA_DIRS:-}"
settings_roots+=("${data_dirs[@]}")
inherited_settings="$system_settings"
for root in "${settings_roots[@]}"; do
  [ -n "$root" ] && [ -e "$root/vulkan/loader_settings.d/vk_loader_settings.json" ] && inherited_settings="$root"
done
# A loader settings file can add or choose drivers itself, so its presence is the operator's choice as well.
mkdir -p "$D/xdg/vulkan/loader_settings.d" && printf '{}\n' > "$D/xdg/vulkan/loader_settings.d/vk_loader_settings.json"
out=$(env XDG_CONFIG_DIRS="$D/xdg" WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
if [ -z "$inherited_settings" ]; then
  check "a loader settings file excludes no driver" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE unset$')"
else
  echo "skip: a loader settings file stands under $inherited_settings, so the planted one proves nothing"
fi
# A planted absent-vendor manifest, so an empty filter cannot pass; its run is the control for the two unset ones.
probe="$D/xdg-probe"
mkdir -p "$probe/config" "$probe/data/vulkan/icd.d" "$probe/home"
# Mirrors present_devices in src/icdexclude.rs: decidable exactly when the code can decide.
nvidia_id=0x10de; amd_id=0x1002; intel_id=0x8086
nvidia_lib=libGLX_nvidia.so.0; amd_lib=libvulkan_radeon.so; intel_lib=libvulkan_intel.so
hasvk_lib=libvulkan_intel_hasvk.so; hasvk_floor=0x0150; hasvk_ceiling=0x1800; broxton_below=0x0a84; cherryview_ids="0x22b0 0x22b1 0x22b2 0x22b3"
decidable=1; skip_reason=""; present=""; present_pairs=""; plant_lib=""
for dev in /sys/bus/pci/devices/*; do
  [ -r "$dev/class" ] || { decidable=0; skip_reason="a PCI device class is unreadable"; break; }
  case "$(cat "$dev/class" 2>/dev/null)" in 0x03*|0X03*) ;; *) continue ;; esac
  [ -r "$dev/vendor" ] || { decidable=0; skip_reason="a display controller vendor is unreadable"; break; }
  [ -r "$dev/device" ] || { decidable=0; skip_reason="a display controller device id is unreadable"; break; }
  present="$present $(cat "$dev/vendor" 2>/dev/null)"
  present_pairs="$present_pairs $(cat "$dev/vendor" 2>/dev/null):$(cat "$dev/device" 2>/dev/null)"
done
if [ "$decidable" = 1 ]; then
  for card in /sys/class/drm/card[0-9]*; do
    [ -e "$card" ] || continue
    case "${card##*/}" in *-*) continue ;; esac
    sub=$(readlink "$card/device/subsystem" 2>/dev/null) || { decidable=0; skip_reason="a DRM card subsystem is unreadable"; break; }
    [ "${sub##*/}" = pci ] || { decidable=0; skip_reason="a DRM card is off the PCI bus"; break; }
    [ -r "$card/device/vendor" ] || { decidable=0; skip_reason="a DRM card vendor is unreadable"; break; }
    [ -r "$card/device/device" ] || { decidable=0; skip_reason="a DRM card device id is unreadable"; break; }
    present="$present $(cat "$card/device/vendor" 2>/dev/null)"
    present_pairs="$present_pairs $(cat "$card/device/vendor" 2>/dev/null):$(cat "$card/device/device" 2>/dev/null)"
  done
fi
[ "$decidable" = 1 ] && [ -z "$present" ] && { decidable=0; skip_reason="no present vendor"; }
[ "$decidable" = 1 ] && [ -n "$system_settings" ] && { decidable=0; skip_reason="a system loader settings file stands under $system_settings"; }
if [ "$decidable" = 1 ]; then
  lower=$(printf '%s' "$present" | tr 'A-FX' 'a-fx')
  case "$lower " in *" $nvidia_id "*) ;; *) plant_lib="$nvidia_lib" ;; esac
  if [ -z "$plant_lib" ]; then case "$lower " in *" $amd_id "*) ;; *) plant_lib="$amd_lib" ;; esac; fi
  if [ -z "$plant_lib" ]; then case "$lower " in *" $intel_id "*) ;; *) plant_lib="$intel_lib" ;; esac; fi
  [ -n "$plant_lib" ] || { decidable=0; skip_reason="every known vendor is present"; }
fi
[ "$decidable" = 1 ] && printf '{"ICD":{"library_path":"%s"}}\n' "$plant_lib" > "$probe/data/vulkan/icd.d/flea_probe_absent_icd.json"
# Mirrors is_hasvk_intel and unused_manifests_detail: only a mixed box holding a Gen7/Gen8 hasvk GPU beside another GPU keeps hasvk.
hasvk_here=0; non_hasvk_here=0
if [ "$decidable" = 1 ]; then
  for pair in $present_pairs; do
    v=${pair%%:*}; d=${pair##*:}
    is_hasvk=0
    if [ "$((v))" -eq "$((intel_id))" ]; then
      { [ "$((d))" -ge "$((hasvk_floor))" ] && [ "$((d))" -lt "$((hasvk_ceiling))" ] && [ "$((d))" -ne "$((broxton_below))" ]; } && is_hasvk=1
      for c in $cherryview_ids; do [ "$((d))" -eq "$((c))" ] && is_hasvk=1; done
    fi
    if [ "$is_hasvk" = 1 ]; then hasvk_here=1; else non_hasvk_here=1; fi
  done
  printf '{"ICD":{"library_path":"%s"}}\n' "$hasvk_lib" > "$probe/data/vulkan/icd.d/flea_probe_hasvk_icd.json"
fi
if [ "$decidable" = 1 ]; then
  out=$(env -u FLEA_GPUI_BACKEND XDG_CONFIG_HOME="$probe/config" XDG_CONFIG_DIRS="" XDG_DATA_HOME="$probe/data" XDG_DATA_DIRS="" HOME="$probe/home" \
    WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
  disabled=$(echo "$out" | sed -n 's/^DRIVERS_DISABLE //p')
  check "a planted absent-vendor manifest is excluded" "1" "$(echo "$disabled" | grep -c 'flea_probe_absent_icd.json')"
  check "and the marker names that same filter" "$disabled" "$(echo "$out" | sed -n 's/^DISABLE_MARKER //p')"
  if [ "$hasvk_here" = 1 ] && [ "$non_hasvk_here" = 1 ]; then
    check "a planted hasvk manifest is kept on a mixed hasvk box" "0" "$(echo "$disabled" | grep -c 'flea_probe_hasvk_icd.json')"
  else
    check "a planted hasvk manifest is excluded on a non-hasvk or hasvk-only box" "1" "$(echo "$disabled" | grep -c 'flea_probe_hasvk_icd.json')"
  fi
  mkdir -p "$probe/config/vulkan/loader_settings.d" && printf '{}\n' > "$probe/config/vulkan/loader_settings.d/vk_loader_settings.json"
  out=$(env -u FLEA_GPUI_BACKEND XDG_CONFIG_HOME="$probe/config" XDG_CONFIG_DIRS="" XDG_DATA_HOME="$probe/data" XDG_DATA_DIRS="" HOME="$probe/home" \
    WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
  check "a loader settings file excludes nothing, planted manifest included" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE unset$')"
  rm "$probe/config/vulkan/loader_settings.d/vk_loader_settings.json"
  out=$(env -u FLEA_GPUI_BACKEND XDG_CONFIG_HOME="$probe/config" XDG_CONFIG_DIRS="" XDG_DATA_HOME="$probe/data" XDG_DATA_DIRS="" HOME="$probe/home" \
    VK_DRIVER_FILES=/tmp/flea-operator-driver.json WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
  check "an operator driver choice excludes nothing, planted manifest included" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE unset$')"
else
  echo "skip: $skip_reason, leaving the decision to the unit tests"
fi
# A new window or the OpenGL retry inherits the shell's own filter, which the launcher decides again in every arm.
for renderer in "" opengl; do
  out=$(env QSG_RHI_BACKEND="$renderer" VK_LOADER_DRIVERS_DISABLE=flea-stale_icd.json FLEA_VK_DISABLE=flea-stale_icd.json \
    WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
  check "an inherited Flea exclusion is decided again${renderer:+ on $renderer}, not passed on" "0" "$(echo "$out" | grep -c 'flea-stale_icd.json')"
  disabled=$(echo "$out" | sed -n 's/^DRIVERS_DISABLE //p')
  check "and the fresh decision${renderer:+ on $renderer} carries its own marker" "$disabled" "$(echo "$out" | sed -n 's/^DISABLE_MARKER //p')"
done
# A marker that leaked into a shell the operator then changed the filter in names another filter, which stays theirs.
out=$(env VK_LOADER_DRIVERS_DISABLE=flea-operator_icd.json FLEA_VK_DISABLE=flea-stale_icd.json \
  WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
check "a filter its leaked marker does not name is the operator's" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE flea-operator_icd.json$')"
check "and the stale marker is not handed on" "1" "$(echo "$out" | grep -c '^DISABLE_MARKER unset$')"
# A main window strips obsolete renderer choices and replaces inherited prefetch ownership.
out=$(env QSG_RHI_BACKEND=opengl FLEA_RENDERER_AUTOMATIC=stale FLEA_PREFETCH=stale FLEA_PREFETCH_SHELL=1 \
  WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
check "GPUI clears the Qt renderer choice" "RENDERER " "$(echo "$out" | grep '^RENDERER ')"
check "GPUI clears the QML retry marker" "AUTOMATIC unset" "$(echo "$out" | grep '^AUTOMATIC ')"
check "GPUI replaces inherited prefetch ownership with its current list" "PREFETCH $CACHE_ROOT/flea/prefetch" "$(echo "$out" | grep '^PREFETCH ')"
out=$(env -u FLEA_BIN WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
check "an unset FLEA_BIN is derived from the running binary" "FLEA_BIN $BIN_REAL" "$(echo "$out" | grep '^FLEA_BIN ')"
out=$(env FLEA_FRONTEND=qml WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
rc=$?
check "the legacy GUI route refuses" "2" "$rc"
check "the legacy GUI route gives one sentence" "flea: the QML frontend is no longer available; unset FLEA_FRONTEND to open the GPUI window" "$out"

# A chooser started from a Flea terminal inherits both variables and must not record over the main window's list.
out=$(env FLEA_PICKER='{"stub":true}' FLEA_PREFETCH="$D/stale-list" FLEA_PREFETCH_SHELL=1 FLEA_UI="$UI_REAL" \
  WAYLAND_DISPLAY=flea-modes-test-display PATH="$D:/usr/bin:/bin" $BIN --pick "$D/reply.json" 2>&1 </dev/null)
check "a chooser drops the prefetch list" "PREFETCH unset" "$(echo "$out" | grep '^PREFETCH ')"
check "and the shell pid with it" "1" "$(echo "$out" | grep -c '^PREFETCH_SHELL unset ')"

sandbox_remove "$D"
