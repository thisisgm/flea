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
  ffmpeg-headless,
  ripgrep,
  bubblewrap,
  util-linux,
  hostapd,
  iputils,
  iproute2,
  networkmanager,
  openssl,
  libnotify,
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
    libnotify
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
  nativeInstallCheckInputs = [ ffmpeg-headless ];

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

    install -Dm644 packaging/airdrop/flea-airdropd.service -t "$out/lib/systemd/system"
    install -Dm644 packaging/airdrop/com.thisisgm.flea.AirDrop.conf -t "$out/share/dbus-1/system.d"
    install -Dm644 packaging/airdrop/com.thisisgm.flea.AirDrop.service -t "$out/share/dbus-1/system-services"
    install -Dm644 packaging/airdrop/com.thisisgm.flea.airdrop.policy -t "$out/share/polkit-1/actions"
    install -Dm644 packaging/airdrop/10-flea-awdl0.link -t "$out/lib/systemd/network"
    install -Dm644 packaging/airdrop/90-flea-airdrop-unmanaged.conf -t "$out/lib/NetworkManager/conf.d"
    install -Dm755 "$out/bin/flea-airdropd" "$out/lib/flea/flea-airdropd"
    unlink "$out/bin/flea-airdropd"
    substituteInPlace "$out/lib/systemd/system/flea-airdropd.service" \
      "$out/share/dbus-1/system-services/com.thisisgm.flea.AirDrop.service" \
      --replace-fail "/usr/lib/flea/flea-airdropd" "$out/lib/flea/flea-airdropd"
    substituteInPlace "$out/lib/systemd/system/flea-airdropd.service" \
      --replace-fail "PATH=/usr/sbin:/usr/bin:/sbin:/bin" \
        "PATH=${lib.makeBinPath [ networkmanager hostapd iputils iproute2 util-linux ]}"
    wrapProgram "$out/bin/flea-airdrop" --suffix PATH : "${lib.makeBinPath [ openssl ]}"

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
    test -x "$out/lib/flea/flea-airdropd"
    "$out/bin/flea-airdrop" --help
    grep -qxF "ExecStart=$out/lib/flea/flea-airdropd" "$out/lib/systemd/system/flea-airdropd.service"
    grep -qxF "Exec=$out/lib/flea/flea-airdropd" "$out/share/dbus-1/system-services/com.thisisgm.flea.AirDrop.service"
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
    mkdir -p "$mime_probe" "$partial_home/mime/application"
    touch "$mime_probe/photo.png" "$mime_probe/readme.md" "$mime_probe/sample.rs" "$mime_probe/custom.abc689"
    printf '50:application/x-abc689:*.abc689\n' > "$partial_home/mime/globs2"
    printf '<mime-type xmlns="http://www.freedesktop.org/standards/shared-mime-info" type="application/x-abc689"><comment>Custom ABC689 document</comment></mime-type>\n' \
      > "$partial_home/mime/application/x-abc689.xml"
    "${pythonEnv}/bin/python3" - "$out/bin/flea" "$mime_probe" "$partial_home" <<'PY'
import json, os, select, subprocess, sys, time

flea_bin, probe_dir, partial_home = sys.argv[1:4]
expected_kinds = ("PNG image", "Markdown document", "Rust source code")
custom_kind = "Custom ABC689 document"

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
        request = (json.dumps({"c": "list", "path": probe_dir, "first": 10, "hidden": False}) + "\n").encode()
        proc.stdin.write(request)
        proc.stdin.flush()
        fd = proc.stdout.fileno()
        buf = bytearray()
        deadline = time.monotonic() + 10.0
        rows_msg = None
        # Sample NDJSON reply: {"t":"rows","listing":1,"start":0,"kinds":["PNG image"]}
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

for label, extra, expect_custom in [
    ("default", {}, False),
    ("partial_home", {"XDG_DATA_HOME": partial_home}, True),
]:
    kinds = list_kinds(extra)
    for want in expected_kinds:
        if want not in kinds:
            sys.exit(f"{label}: missing expected MIME kind {want!r} in {kinds!r}")
    if (custom_kind in kinds) != expect_custom:
        sys.exit(f"{label}: custom_kind present={custom_kind in kinds}, expected={expect_custom}, kinds={kinds!r}")
print("MIME_PROBE_DETERMINISTIC_PASS")
PY
    # Verify libffmpegthumbnailer C struct layout matches src/backend/thumbworker.rs.
    $CC -std=c11 -I"${ffmpegthumbnailer}/include/libffmpegthumbnailer" -fsyntax-only -x c - <<'C'
#include <stddef.h>
#include <stdint.h>
#include "videothumbnailerc.h"
struct rust_vt { int a; int b; char *c; int d; int e; int f; int g; void *h; int i; int j; void *k; };
struct rust_id { uint8_t *a; int b; int c; int d; int e; void *f; };
_Static_assert(sizeof(video_thumbnailer) == sizeof(struct rust_vt), "video_thumbnailer size");
_Static_assert(offsetof(video_thumbnailer, overlay_film_strip) == offsetof(struct rust_vt, d), "overlay_film_strip offset");
_Static_assert(offsetof(video_thumbnailer, tdata) == offsetof(struct rust_vt, k), "tdata offset");
_Static_assert(sizeof(image_data) == sizeof(struct rust_id), "image_data size");
_Static_assert(offsetof(image_data, image_data_ptr) == offsetof(struct rust_id, a), "image_data_ptr offset");
_Static_assert(offsetof(image_data, image_data_size) == offsetof(struct rust_id, b), "image_data_size offset");
C
    echo "FFMPEGTHUMBNAILER_ABI_PASS"
    probe_video="$TMPDIR/probe.mp4"
    ffmpeg -hide_banner -loglevel error -f lavfi -i color=c=blue:s=64x64:d=0.5 -pix_fmt yuv420p "$probe_video"
    # Verify both thumbnail workers resolve dlopen codec libraries via ELF RUNPATH under a cleared environment.
    "${pythonEnv}/bin/python3" - "$out/bin/.flea-wrapped" "$probe_video" <<'PY'
import array, os, socket, struct, subprocess, sys, tempfile

exe, video_path = sys.argv[1:3]

def decode_video(sock, film_strip):
    reply_parent, reply_child = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
    try:
        with open(video_path, "rb") as src, tempfile.TemporaryFile() as out:
            fds = array.array("i", [src.fileno(), out.fileno(), reply_child.fileno()])
            sock.sendmsg([struct.pack("<IB", 64, int(film_strip))], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, fds)])
            reply_child.close()
            reply_parent.settimeout(10.0)
            verdict = reply_parent.recv(1)
            if verdict != b"S":
                sys.exit(f"thumb-worker film_strip={film_strip} verdict={verdict!r}, expected b'S'")
            out.seek(0)
            data = out.read()
            if not data.startswith(b"\x89PNG\r\n\x1a\n") or len(data) < 64:
                sys.exit(f"thumb-worker film_strip={film_strip} produced invalid PNG ({len(data)} bytes)")
            return data
    finally:
        reply_parent.close()
        reply_child.close()

for flag in ("--image-thumb-worker", "--thumb-worker"):
    parent, child = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
    proc = None
    try:
        proc = subprocess.Popen([exe, flag], stdin=child.fileno(), env={}, close_fds=True)
        child.close()
        parent.settimeout(5.0)
        byte = parent.recv(1)
        if byte == b"L":
            sys.exit(f"{flag} returned NO_LIBRARY ('L') under cleared env")
        if byte not in (b"R", b"K"):
            sys.exit(f"{flag} returned unexpected handshake byte {byte!r}")
        if flag == "--thumb-worker" and byte == b"R":
            plain = decode_video(parent, False)
            strip = decode_video(parent, True)
            if plain == strip:
                sys.exit("thumb-worker overlay_film_strip=1 produced identical PNG to overlay_film_strip=0")
            print("THUMB_WORKER_FILMSTRIP_DECODE_PASS")
    finally:
        parent.close()
        child.close()
        if proc is not None and proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=3.0)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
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
