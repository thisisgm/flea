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

    install -Dm644 packaging/flea.portal \
      -t "$out/share/xdg-desktop-portal/portals"
    install -Dm644 packaging/org.freedesktop.impl.portal.desktop.flea.service \
      packaging/com.thisisgm.flea.FileManager1.service \
      -t "$out/share/dbus-1/services"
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
    substituteInPlace "$out/share/dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service" \
      --replace-fail "Exec=/usr/lib/flea/flea-portal" "Exec=$out/lib/flea/flea-portal"
    substituteInPlace "$out/share/dbus-1/services/com.thisisgm.flea.FileManager1.service" \
      --replace-fail "Exec=/usr/lib/flea/flea-filemanager1" "Exec=$out/lib/flea/flea-filemanager1"

    for bin in flea flea-gui; do
      wrapProgram "$out/bin/$bin" \
        --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath runtimeLibs}" \
        --prefix PATH : "${lib.makeBinPath runtimeTools}" \
        --prefix XDG_DATA_DIRS : "${shared-mime-info}/share:${hicolor-icon-theme}/share"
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
    test -f "$out/share/xdg-desktop-portal/portals/flea.portal"
    test -f "$out/share/dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service"
    test -f "$out/share/dbus-1/services/com.thisisgm.flea.FileManager1.service"
    test -f "$out/share/licenses/flea/LICENSE"
    test -f "$out/share/licenses/flea/THIRD-PARTY-LICENSES.txt"
    test -f "$out/share/flea/i18n/en/flea.json"
    if grep -rn "/usr/lib/flea\|/usr/bin/flea" \
      "$out/share/applications/com.thisisgm.flea.desktop" \
      "$out/share/dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service" \
      "$out/share/dbus-1/services/com.thisisgm.flea.FileManager1.service"; then
      echo "found unresolved /usr path in installed desktop or D-Bus file" >&2
      exit 1
    fi
    mime_probe="$TMPDIR/flea-nix-mime-probe"
    mkdir -p "$mime_probe"
    touch "$mime_probe/photo.png" "$mime_probe/readme.md" "$mime_probe/sample.rs"
    reply="$( (printf '{"c":"list","path":"%s","first":10,"hidden":false}\n' "$mime_probe"; sleep 0.3) | "$out/bin/flea" --backend )"
    for expected in "PNG image" "Markdown document" "Rust source code"; do
      if ! printf '%s\n' "$reply" | grep -qF "$expected"; then
        echo "missing expected MIME kind '$expected' in backend reply: $reply" >&2
        exit 1
      fi
    done
    runHook postInstallCheck
  '';

  meta = {
    description = "Fast, keyboard-first GUI and TUI file manager for Linux";
    homepage = "https://github.com/thisisgm/flea";
    license = lib.licenses.mit;
    mainProgram = "flea";
    platforms = lib.platforms.linux;
  };
}
