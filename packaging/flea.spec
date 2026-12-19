# Build from a native release tarball with --define 'flea_version X.Y.Z'.
%global debug_package %{nil}
Name:           flea
Version:        %{flea_version}
Release:        1%{?dist}
Summary:        Fast keyboard-first file manager for Linux
License:        MIT
URL:            https://github.com/thisisgm/flea
Source0:        %{name}-v%{version}-linux-%{_arch}.tar.gz
ExclusiveArch:  x86_64 aarch64
BuildRequires:  make
BuildRequires:  systemd-rpm-macros
Requires:       python3
Requires:       python3-gobject
Requires:       expect
Requires:       bubblewrap
Recommends:     polkit
%if 0%{?suse_version}
Recommends:     libnotify-tools
%else
Recommends:     libnotify
%endif
Suggests:       bluez
Suggests:       hostapd
Suggests:       openssl
%{?systemd_requires}

%description
Flea is a keyboard-first GUI and TUI file manager. It includes the
flea-airdrop client and the flea-airdropd system radio service.

%prep
%setup -q -n %{name}-%{version}-linux-%{_arch}

%install
%make_install BINARY_DIR=. VERSION=%{version} NO_ARCH_ASSETS=1 SYSTEMD_UNIT_DIR=%{_unitdir}

%post
%systemd_post flea-airdropd.service

%preun
%systemd_preun flea-airdropd.service

%postun
%systemd_postun flea-airdropd.service

%files
%{_bindir}/flea
%{_bindir}/flea-gui
%{_bindir}/flea-airdrop
/usr/lib/flea/
%{_datadir}/applications/com.thisisgm.flea.desktop
%{_datadir}/dbus-1/services/com.thisisgm.flea.FileManager1.service
%{_datadir}/dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service
%{_datadir}/dbus-1/system.d/com.thisisgm.flea.AirDrop.conf
%{_datadir}/dbus-1/system-services/com.thisisgm.flea.AirDrop.service
%{_datadir}/flea/
%{_datadir}/icons/hicolor/scalable/apps/com.thisisgm.flea.svg
%{_datadir}/icons/hicolor/scalable/apps/com.thisisgm.flea-logo.svg
%{_datadir}/metainfo/com.thisisgm.flea.metainfo.xml
%{_datadir}/polkit-1/actions/com.thisisgm.flea.airdrop.policy
%{_datadir}/xdg-desktop-portal/portals/flea.portal
%{_unitdir}/flea-airdropd.service
/usr/lib/systemd/network/10-flea-awdl0.link
/usr/lib/NetworkManager/conf.d/90-flea-airdrop-unmanaged.conf
%license %{_datadir}/licenses/flea/LICENSE
%license %{_datadir}/licenses/flea/THIRD-PARTY-LICENSES.txt
