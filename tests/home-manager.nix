{
  flakePath ? toString ./..,
  system ? builtins.currentSystem,
}:
let
  flakeDir = builtins.toPath flakePath;
  flake = builtins.getFlake ("path:" + flakePath);
  nixpkgs = flake.inputs.nixpkgs;
  pkgs = import nixpkgs { inherit system; };
  lib = nixpkgs.lib;

  toolchainToml = builtins.fromTOML (builtins.readFile (flakeDir + "/rust-toolchain.toml"));
  wantRustc = toolchainToml.toolchain.channel;

  homeManagerStub =
    { lib, ... }:
    {
      options.home.packages = lib.mkOption {
        type = lib.types.listOf lib.types.package;
        default = [ ];
      };
      options.xdg.dataFile = lib.mkOption {
        type = lib.types.attrsOf (
          lib.types.submodule {
            options.source = lib.mkOption {
              type = lib.types.path;
            };
          }
        );
        default = { };
      };
    };

  evalHomeManager =
    extra:
    lib.evalModules {
      specialArgs = { inherit pkgs; };
      modules = [
        homeManagerStub
        flake.homeManagerModules.default
        extra
      ];
    };

  flakePackage = flake.packages.${system}.default;
  overlayPackage = (import nixpkgs {
    inherit system;
    overlays = [ flake.overlays.default ];
  }).flea;
  homeManagerDefaultPackage = (evalHomeManager { programs.flea.enable = true; }).config.programs.flea.package;

  rustcVersionOf =
    pkg:
    let
      rustInputs = builtins.filter (
        d: d != null && lib.hasPrefix "rust-" (d.name or "")
      ) (pkg.nativeBuildInputs or [ ]);
      hasWant = builtins.any (d: lib.hasInfix wantRustc (d.name or "")) rustInputs;
    in
    if hasWant then wantRustc else builtins.throw "missing rust ${wantRustc} in ${pkg.name}";

  combos = [
    { enable = false; portalEnable = false; fileManager1Enable = false; wantDataFiles = [ ]; }
    { enable = true; portalEnable = false; fileManager1Enable = false; wantDataFiles = [ ]; }
    {
      enable = true;
      portalEnable = true;
      fileManager1Enable = false;
      wantDataFiles = [
        "dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service"
        "xdg-desktop-portal/portals/flea.portal"
      ];
    }
    {
      enable = true;
      portalEnable = false;
      fileManager1Enable = true;
      wantDataFiles = [
        "dbus-1/services/com.thisisgm.flea.FileManager1.service"
      ];
    }
    {
      enable = true;
      portalEnable = true;
      fileManager1Enable = true;
      wantDataFiles = [
        "dbus-1/services/com.thisisgm.flea.FileManager1.service"
        "dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service"
        "xdg-desktop-portal/portals/flea.portal"
      ];
    }
  ];

  checkCombo =
    combo:
    let
      evaluated = evalHomeManager {
        programs.flea = {
          inherit (combo) enable portalEnable fileManager1Enable;
        };
      };
      gotFiles = builtins.sort builtins.lessThan (builtins.attrNames evaluated.config.xdg.dataFile);
      gotPackages = builtins.length evaluated.config.home.packages;
      wantPackages = if combo.enable then 1 else 0;
    in
    assert gotPackages == wantPackages;
    assert gotFiles == combo.wantDataFiles;
    true;

  customPackage = pkgs.hello;
  overrideEvaluation = evalHomeManager {
    programs.flea = {
      enable = true;
      package = customPackage;
    };
  };
in
assert rustcVersionOf flakePackage == wantRustc;
assert rustcVersionOf overlayPackage == wantRustc;
assert rustcVersionOf homeManagerDefaultPackage == wantRustc;
assert flakePackage.passthru.installDesktopServices == true;
assert homeManagerDefaultPackage.passthru.installDesktopServices == false;
assert builtins.all checkCombo combos;
assert overrideEvaluation.config.home.packages == [ customPackage ];
{
  ok = true;
  rustc = wantRustc;
  version = flakePackage.version;
  combinations = builtins.length combos;
}
