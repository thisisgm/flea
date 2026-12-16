self:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  fleaConfig = config.programs.flea;
in
{
  options.programs.flea = {
    enable = lib.mkEnableOption "Flea file manager";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.flea.override {
        installDesktopServices = false;
      };
      defaultText = lib.literalExpression ''
        inputs.flea.packages.''${pkgs.stdenv.hostPlatform.system}.flea.override {
          installDesktopServices = false;
        }
      '';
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

  config = lib.mkIf fleaConfig.enable {
    home.packages = [ fleaConfig.package ];

    xdg.dataFile = {
      "xdg-desktop-portal/portals/flea.portal" = lib.mkIf fleaConfig.portalEnable {
        source = "${fleaConfig.package}/share/flea/services/flea.portal";
      };
      "dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service" =
        lib.mkIf fleaConfig.portalEnable
          {
            source = "${fleaConfig.package}/share/flea/services/org.freedesktop.impl.portal.desktop.flea.service";
          };
      "dbus-1/services/com.thisisgm.flea.FileManager1.service" =
        lib.mkIf fleaConfig.fileManager1Enable
          {
            source = "${fleaConfig.package}/share/flea/services/com.thisisgm.flea.FileManager1.service";
          };
    };
  };
}
