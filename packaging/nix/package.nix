{
  lib,
  rustPlatform,
  pkg-config,
  makeWrapper,
  python3,
  expect,
  fontconfig,
  freetype,
  libGL,
  libxkbcommon,
  wayland,
  libx11,
  libxcb,
  vulkan-loader,
  poppler,
  cairo,
  mpv-unwrapped,
  libheif,
  libjpeg_turbo,
  libpng,
  libwebp,
  ffmpegthumbnailer,
  ripgrep,
  bubblewrap,
  util-linux,
  xdg-utils,
  wl-clipboard,
  diffutils,
  shared-mime-info,
  hicolor-icon-theme,
  gobject-introspection,
  glib,
  installDesktopServices ? true,
}:
let
  cargoToml = lib.importTOML ../../Cargo.toml;
  version = cargoToml.package.version;

  pythonEnv = python3.withPackages (ps: [ ps.pygobject3 ]);

  runtimeLibs = [
    vulkan-loader
    wayland
    libxkbcommon
    libGL
    fontconfig
    freetype
    libxcb
    libx11
    poppler
    cairo
    mpv-unwrapped
    libheif
    libjpeg_turbo
    libpng
    libwebp
    ffmpegthumbnailer
  ];

  runtimeTools = [
    ripgrep
    bubblewrap
    util-linux
    xdg-utils
    wl-clipboard
    diffutils
    ffmpegthumbnailer
    glib.bin
  ];

  giTypelibPath = lib.makeSearchPath "lib/girepository-1.0" [
    glib
    gobject-introspection
  ];
in
rustPlatform.buildRustPackage {
  pname = "flea";
  inherit version;

  src = lib.cleanSource ../..;

  cargoLock = {
    lockFile = ../../Cargo.lock;
    outputHashes = {
      "gpui-0.3.0" = "sha256-eIb5d+PdeeD4uoecbk8SrvZ4ISfdwW+HvWw0xzwK0Yw=";
    };
  };

  cargoBuildFlags = [
    "--workspace"
    "--bins"
  ];

  nativeBuildInputs = [
    pkg-config
    makeWrapper
  ];

  buildInputs = [
    fontconfig
    freetype
    libGL
    libxkbcommon
    wayland
    libx11
    libxcb
    vulkan-loader
  ];

  doCheck = false;

  postInstall = ''
    install -Dm755 tools/flea-gio-auth "$out/lib/flea/flea-gio-auth"
    install -Dm755 tools/flea-udisks "$out/lib/flea/flea-udisks"
    install -Dm755 tools/flea-portal "$out/lib/flea/flea-portal"
    install -Dm755 tools/flea-filemanager1 "$out/lib/flea/flea-filemanager1"
    install -Dm755 tools/flea-mpris "$out/lib/flea/flea-mpris"
    install -Dm644 tools/flea_helper.py tools/flea_portal_request.py \
      tools/flea_udisks_properties.py tools/flea_udisks_volume.py \
      -t "$out/lib/flea"

    for script in flea-udisks flea-portal flea-filemanager1 flea-mpris; do
      substituteInPlace "$out/lib/flea/$script" \
        --replace-fail "#!/usr/bin/env python3" "#!${pythonEnv}/bin/python3"
      wrapProgram "$out/lib/flea/$script" \
        --prefix PATH : "$out/bin:${lib.makeBinPath runtimeTools}" \
        --prefix GI_TYPELIB_PATH : "${giTypelibPath}"
    done
    substituteInPlace "$out/lib/flea/flea-gio-auth" \
      --replace-fail "#!/usr/bin/env -S expect -f" "#!${expect}/bin/expect -f"
    wrapProgram "$out/lib/flea/flea-gio-auth" \
      --prefix PATH : "${lib.makeBinPath [ glib.bin ]}"

    install -Dm644 packaging/flea.portal \
      packaging/org.freedesktop.impl.portal.desktop.flea.service \
      packaging/com.thisisgm.flea.FileManager1.service \
      -t "$out/share/flea/services"
    substituteInPlace "$out/share/flea/services/org.freedesktop.impl.portal.desktop.flea.service" \
      --replace-fail "Exec=/usr/lib/flea/flea-portal" "Exec=$out/lib/flea/flea-portal"
    substituteInPlace "$out/share/flea/services/com.thisisgm.flea.FileManager1.service" \
      --replace-fail "Exec=/usr/lib/flea/flea-filemanager1" "Exec=$out/lib/flea/flea-filemanager1"

    ${lib.optionalString installDesktopServices ''
      install -Dm644 "$out/share/flea/services/flea.portal" \
        -t "$out/share/xdg-desktop-portal/portals"
      install -Dm644 "$out/share/flea/services/org.freedesktop.impl.portal.desktop.flea.service" \
        "$out/share/flea/services/com.thisisgm.flea.FileManager1.service" \
        -t "$out/share/dbus-1/services"
    ''}

    install -Dm644 packaging/com.thisisgm.flea.desktop \
      -t "$out/share/applications"
    install -Dm644 packaging/com.thisisgm.flea.metainfo.xml \
      -t "$out/share/metainfo"
    install -Dm644 packaging/com.thisisgm.flea.svg packaging/com.thisisgm.flea-logo.svg \
      -t "$out/share/icons/hicolor/scalable/apps"
    install -Dm644 LICENSE THIRD-PARTY-LICENSES.txt \
      -t "$out/share/licenses/flea"

    install -Dm644 ui/qmldir ui/*.qml ui/*.js -t "$out/share/flea/ui"
    install -Dm644 ui/js/*.js ui/js/*.mjs -t "$out/share/flea/ui/js"
    install -Dm644 ui/vendor/*.mjs -t "$out/share/flea/ui/vendor"
    install -Dm644 ui/vendor/LICENSES/* -t "$out/share/flea/ui/vendor/LICENSES"
    install -Dm644 ui/boot/shell.qml ui/boot/picker.qml ui/boot/fleatab.qml ui/boot/tabtearoff.qml \
      -t "$out/share/flea/ui/boot"
    install -Dm644 shelf/manifest.json shelf/README.md shelf/*.qml shelf/*.js \
      -t "$out/share/flea/shelf"
    for catalog in i18n/*/flea.json; do
      install -Dm644 "$catalog" "$out/share/flea/$catalog"
    done

    sed -i "s/^  \"version\": \"[^\"]*\",\$/  \"version\": \"${version}\",/" "$out/share/flea/shelf/manifest.json"
    grep -qF "  \"version\": \"${version}\"," "$out/share/flea/shelf/manifest.json"

    substituteInPlace "$out/share/applications/com.thisisgm.flea.desktop" \
      --replace-fail "Exec=flea --gui %f" "Exec=$out/bin/flea --gui %f"

    for bin in flea flea-gui; do
      wrapProgram "$out/bin/$bin" \
        --suffix PATH : "${lib.makeBinPath runtimeTools}" \
        --suffix XDG_DATA_DIRS : "${shared-mime-info}/share:${hicolor-icon-theme}/share"
    done
  '';

  # Patch ELF RUNPATH directly after shrinkRPATH so dlopen libs work under bwrap --clearenv without leaking LD_LIBRARY_PATH to launched apps.
  postFixup = ''
    for bin in "$out/bin/.flea-wrapped" "$out/bin/.flea-gui-wrapped"; do
      patchelf --add-rpath "${lib.makeLibraryPath runtimeLibs}" "$bin"
    done
  '';

  doInstallCheck = true;
  installCheckPhase = ''
    runHook preInstallCheck
    printed="$("$out/bin/flea" --version)"
    if [ "$printed" != "${version}" ]; then
      echo "flea --version expected ${version}, got '$printed'" >&2
      exit 1
    fi
    test -x "$out/bin/flea-gui"
    test -f "$out/share/applications/com.thisisgm.flea.desktop"
    test -f "$out/share/metainfo/com.thisisgm.flea.metainfo.xml"
    test -f "$out/share/icons/hicolor/scalable/apps/com.thisisgm.flea.svg"
    test -f "$out/share/flea/services/flea.portal"
    test -f "$out/share/flea/services/org.freedesktop.impl.portal.desktop.flea.service"
    test -f "$out/share/flea/services/com.thisisgm.flea.FileManager1.service"
    ${lib.optionalString installDesktopServices ''
      test -f "$out/share/xdg-desktop-portal/portals/flea.portal"
      test -f "$out/share/dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service"
      test -f "$out/share/dbus-1/services/com.thisisgm.flea.FileManager1.service"
    ''}
    ${lib.optionalString (!installDesktopServices) ''
      test ! -e "$out/share/xdg-desktop-portal/portals/flea.portal"
      test ! -e "$out/share/dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service"
      test ! -e "$out/share/dbus-1/services/com.thisisgm.flea.FileManager1.service"
    ''}
    test -f "$out/share/licenses/flea/LICENSE"
    test -f "$out/share/licenses/flea/THIRD-PARTY-LICENSES.txt"
    test -f "$out/share/flea/i18n/en/flea.json"
    if grep -rn "/usr/lib/flea\|/usr/bin/flea" \
      "$out/share/applications/com.thisisgm.flea.desktop" \
      "$out/share/flea/services/org.freedesktop.impl.portal.desktop.flea.service" \
      "$out/share/flea/services/com.thisisgm.flea.FileManager1.service"; then
      echo "found unresolved /usr path in installed desktop or D-Bus file" >&2
      exit 1
    fi
    if grep -q "LD_LIBRARY_PATH" "$out/bin/flea" "$out/bin/flea-gui"; then
      echo "wrappers must not export LD_LIBRARY_PATH to child applications" >&2
      exit 1
    fi
    mime_probe="$TMPDIR/flea-nix-mime-probe"
    partial_home="$TMPDIR/flea-nix-partial-home"
    mkdir -p "$mime_probe" "$partial_home/mime"
    touch "$mime_probe/photo.png" "$mime_probe/readme.md" "$mime_probe/sample.rs" "$mime_probe/custom.abc689"
    printf '50:application/x-abc689:*.abc689\n' > "$partial_home/mime/globs2"
    "${pythonEnv}/bin/python3" - "$out/bin/flea" "$mime_probe" "$partial_home" <<'PY'
import json, os, select, subprocess, sys, time

flea_bin, probe_dir, partial_home = sys.argv[1:4]
expected_kinds = ("PNG image", "Markdown document", "Rust source code")

def list_kinds(extra_env):
    env = os.environ.copy()
    env.update(extra_env)
    proc = subprocess.Popen(
        [flea_bin, "--backend"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        bufsize=0,
        env=env,
    )
    try:
        req = (json.dumps({"c": "list", "path": probe_dir, "first": 10, "hidden": False}) + "\n").encode()
        proc.stdin.write(req)
        proc.stdin.flush()
        fd = proc.stdout.fileno()
        buf = bytearray()
        deadline = time.monotonic() + 10.0
        rows_msg = None
        while time.monotonic() < deadline and rows_msg is None:
            while b"\n" in buf:
                raw, _, rest = buf.partition(b"\n")
                buf = bytearray(rest)
                msg = json.loads(raw.decode("utf-8"))
                if msg.get("t") == "rows":
                    rows_msg = msg
                    break
            if rows_msg is not None:
                break
            ready, _, _ = select.select([fd], [], [], max(0.05, deadline - time.monotonic()))
            if not ready:
                continue
            chunk = os.read(fd, 65536)
            if not chunk:
                break
            buf.extend(chunk)
        try:
            proc.stdin.write(b'{"c":"quit"}\n')
            proc.stdin.flush()
            proc.stdin.close()
        except BrokenPipeError:
            pass
        proc.wait(timeout=5.0)
        if rows_msg is None:
            sys.exit(f"no rows reply from flea --backend (stderr={proc.stderr.read()!r})")
        return rows_msg.get("kinds", [])
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()

for label, extra in [("default", {}), ("partial_home", {"XDG_DATA_HOME": partial_home})]:
    kinds = list_kinds(extra)
    for want in expected_kinds:
        if want not in kinds:
            sys.exit(f"{label}: missing expected MIME kind {want!r} in {kinds!r}")
print("MIME_PROBE_DETERMINISTIC_PASS")
PY
    # Verify both thumbnail workers resolve dlopen codec libraries via ELF RUNPATH under a cleared environment.
    "${pythonEnv}/bin/python3" - "$out/bin/.flea-wrapped" <<'PY'
import socket, subprocess, sys

exe = sys.argv[1]
for flag in ("--image-thumb-worker", "--thumb-worker"):
    parent, child = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
    try:
        proc = subprocess.Popen([exe, flag], stdin=child.fileno(), env={}, close_fds=True)
        child.close()
        parent.settimeout(5.0)
        byte = parent.recv(1)
        proc.terminate()
        try:
            proc.wait(timeout=3.0)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        if byte == b"L":
            sys.exit(f"{flag} returned NO_LIBRARY ('L') under cleared env")
        if byte not in (b"R", b"N"):
            sys.exit(f"{flag} returned unexpected handshake byte {byte!r}")
    finally:
        parent.close()
print("WORKER_CLEARED_ENV_HANDSHAKE_PASS")
PY
    runHook postInstallCheck
  '';

  passthru = {
    inherit installDesktopServices;
  };

  meta = {
    description = "Fast, keyboard-first GUI and TUI file manager for Linux";
    homepage = "https://github.com/thisisgm/flea";
    license = lib.licenses.mit;
    mainProgram = "flea";
    platforms = lib.platforms.linux;
  };
}
