# PKGBUILD package() runs make DESTDIR="$pkgdir" VERSION="$pkgver-$pkgrel" install after build() fills target/.
ifneq ($(filter-out install-airdrop,$(or $(MAKECMDGOALS),install)),)
ifeq ($(strip $(VERSION)),)
$(error VERSION is required: make DESTDIR=<root> VERSION=<pkgver>-<pkgrel> install)
endif
endif

BINARY_DIR ?= target/release
TOOL_DIR ?= tools
SYSTEMD_UNIT_DIR ?= /usr/lib/systemd/system
NETWORKMANAGER_LIB ?= /usr/lib/NetworkManager

.PHONY: install install-airdrop
install: install-airdrop
	install -Dm755 $(BINARY_DIR)/flea "$(DESTDIR)/usr/bin/flea"
	install -Dm755 $(BINARY_DIR)/flea-gui "$(DESTDIR)/usr/bin/flea-gui"
	install -Dm755 $(TOOL_DIR)/flea-gio-auth "$(DESTDIR)/usr/lib/flea/flea-gio-auth"
	install -Dm755 $(TOOL_DIR)/flea-udisks "$(DESTDIR)/usr/lib/flea/flea-udisks"
	install -Dm644 $(TOOL_DIR)/flea_helper.py $(TOOL_DIR)/flea_portal_request.py \
	  $(TOOL_DIR)/flea_udisks_properties.py $(TOOL_DIR)/flea_udisks_volume.py -t "$(DESTDIR)/usr/lib/flea"
# The portal backend, its registration and its D-Bus activation; xdg-desktop-portal reads portals/ out of every data dir.
	install -Dm755 $(TOOL_DIR)/flea-portal "$(DESTDIR)/usr/lib/flea/flea-portal"
	install -Dm644 packaging/flea.portal -t "$(DESTDIR)/usr/share/xdg-desktop-portal/portals"
	install -Dm644 packaging/org.freedesktop.impl.portal.desktop.flea.service -t "$(DESTDIR)/usr/share/dbus-1/services"
# Vendor-named like dolphin's, thunar's and nemo's: nautilus owns the plain FileManager1 service path, so pacman would refuse it.
	install -Dm755 $(TOOL_DIR)/flea-filemanager1 "$(DESTDIR)/usr/lib/flea/flea-filemanager1"
	install -Dm644 packaging/com.thisisgm.flea.FileManager1.service -t "$(DESTDIR)/usr/share/dbus-1/services"
	install -Dm755 $(TOOL_DIR)/flea-mpris "$(DESTDIR)/usr/lib/flea/flea-mpris"
	install -Dm644 packaging/com.thisisgm.flea.desktop -t "$(DESTDIR)/usr/share/applications"
	install -Dm644 packaging/com.thisisgm.flea.metainfo.xml -t "$(DESTDIR)/usr/share/metainfo"
	install -Dm644 packaging/com.thisisgm.flea.svg packaging/com.thisisgm.flea-logo.svg -t "$(DESTDIR)/usr/share/icons/hicolor/scalable/apps"
	install -Dm644 LICENSE THIRD-PARTY-LICENSES.txt -t "$(DESTDIR)/usr/share/licenses/flea"
# Issue 173: an alpm hook, not a scriptlet, prints the per-user undo commands on removal.
ifneq ($(strip $(NO_ARCH_ASSETS)),1)
	install -Dm644 packaging/flea.hook -t "$(DESTDIR)/usr/share/libalpm/hooks"
endif
# paths.rs looks for /usr/share/flea/ui/boot/shell.qml, so the UI ships as data beside the binary.
	install -Dm644 ui/qmldir ui/*.qml ui/*.js -t "$(DESTDIR)/usr/share/flea/ui"
	install -Dm644 ui/js/*.js ui/js/*.mjs -t "$(DESTDIR)/usr/share/flea/ui/js"
	install -Dm644 ui/vendor/*.mjs -t "$(DESTDIR)/usr/share/flea/ui/vendor"
	install -Dm644 ui/vendor/LICENSES/* -t "$(DESTDIR)/usr/share/flea/ui/vendor/LICENSES"
# The shell, the picker and the two tab tear-off windows, in their own directory so ui/qmldir's singletons stay off the startup path.
	install -Dm644 ui/boot/shell.qml ui/boot/picker.qml ui/boot/fleatab.qml ui/boot/tabtearoff.qml -t "$(DESTDIR)/usr/share/flea/ui/boot"
# The bar plugin, flat as src/shelfplugin.rs copies it into the user's plugin directory when the shelf is enabled.
	install -Dm644 shelf/manifest.json shelf/README.md shelf/*.qml shelf/*.js -t "$(DESTDIR)/usr/share/flea/shelf"
	sh packaging/install-bundled-plugins.sh examples/plugins "$(DESTDIR)/usr/share/flea/plugins"
# Only the catalogs, which src/i18n/mod.rs reads from /usr/share/flea/i18n; the rest of i18n/ is build and test data.
	for catalog in i18n/*/flea.json; do install -Dm644 "$$catalog" "$(DESTDIR)/usr/share/flea/$$catalog" || exit 1; done
# The package's own version on the copy, so every build and rebuild replaces the user's (docs/release.md).
	sed -i "s/^  \"version\": \"[^\"]*\",\$$/  \"version\": \"$(VERSION)\",/" "$(DESTDIR)/usr/share/flea/shelf/manifest.json"
	grep -qF "  \"version\": \"$(VERSION)\"," "$(DESTDIR)/usr/share/flea/shelf/manifest.json" || { echo "flea: /usr/share/flea/shelf/manifest.json does not carry the version $(VERSION)" >&2; exit 1; }
ifneq ($(strip $(NO_ARCH_ASSETS)),1)
# Omarchy's own Commons and Ui, in ui and in ui/boot, because qs.Commons resolves against the config root ui/boot launches from.
	ln -sfn /usr/share/omarchy/shell/Commons "$(DESTDIR)/usr/share/flea/ui/Commons"
	ln -sfn /usr/share/omarchy/shell/Ui "$(DESTDIR)/usr/share/flea/ui/Ui"
	ln -sfn /usr/share/omarchy/shell/Commons "$(DESTDIR)/usr/share/flea/ui/boot/Commons"
	ln -sfn /usr/share/omarchy/shell/Ui "$(DESTDIR)/usr/share/flea/ui/boot/Ui"
endif

install-airdrop:
	install -Dm755 $(BINARY_DIR)/flea-airdrop "$(DESTDIR)/usr/bin/flea-airdrop"
	install -Dm755 $(BINARY_DIR)/flea-airdropd "$(DESTDIR)/usr/lib/flea/flea-airdropd"
	install -Dm644 packaging/airdrop/flea-airdropd.service -t "$(DESTDIR)$(SYSTEMD_UNIT_DIR)"
	install -Dm644 packaging/airdrop/com.thisisgm.flea.AirDrop.conf -t "$(DESTDIR)/usr/share/dbus-1/system.d"
	install -Dm644 packaging/airdrop/com.thisisgm.flea.AirDrop.service -t "$(DESTDIR)/usr/share/dbus-1/system-services"
	install -Dm644 packaging/airdrop/com.thisisgm.flea.airdrop.policy -t "$(DESTDIR)/usr/share/polkit-1/actions"
	install -Dm644 packaging/airdrop/10-flea-awdl0.link -t "$(DESTDIR)/usr/lib/systemd/network"
	install -Dm644 packaging/airdrop/90-flea-airdrop-unmanaged.conf -t "$(DESTDIR)$(NETWORKMANAGER_LIB)/conf.d"
