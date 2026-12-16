self:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.flea;
in
{
  options.programs.flea = {
    enable = lib.mkEnableOption "Flea file manager";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.flea;
      defaultText = lib.literalExpression "inputs.flea.packages.\${pkgs.stdenv.hostPlatform.system}.flea";
      description = "The Flea package to install.";
    };

    portalEnable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Install Flea's user-scoped XDG file chooser portal files.";
    };

    fileManager1Enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Install Flea's user-scoped org.freedesktop.FileManager1 D-Bus service.";
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];

    xdg.dataFile = {
      "xdg-desktop-portal/portals/flea.portal" = lib.mkIf cfg.portalEnable {
        source = "${cfg.package}/share/xdg-desktop-portal/portals/flea.portal";
      };
      "dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service" = lib.mkIf cfg.portalEnable {
        source = "${cfg.package}/share/dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service";
      };
      "dbus-1/services/com.thisisgm.flea.FileManager1.service" = lib.mkIf cfg.fileManager1Enable {
        source = "${cfg.package}/share/dbus-1/services/com.thisisgm.flea.FileManager1.service";
      };
    };
  };
}
