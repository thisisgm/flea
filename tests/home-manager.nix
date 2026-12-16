{
  flakePath ? ./..,
  system ? builtins.currentSystem,
}:
let
  flake = builtins.getFlake (toString flakePath);
  nixpkgs = flake.inputs.nixpkgs;
  pkgs = import nixpkgs { inherit system; };
  lib = nixpkgs.lib;

  toolchainToml = builtins.fromTOML (builtins.readFile (flakePath + "/rust-toolchain.toml"));
  wantRustc = toolchainToml.toolchain.channel;

  hmStub =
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

  evalHm =
    extra:
    lib.evalModules {
      specialArgs = { inherit pkgs; };
      modules = [
        hmStub
        flake.homeManagerModules.default
        extra
      ];
    };

  flakePkg = flake.packages.${system}.default;
  overlayPkg = (import nixpkgs {
    inherit system;
    overlays = [ flake.overlays.default ];
  }).flea;
  hmDefaultPkg = (evalHm { programs.flea.enable = true; }).config.programs.flea.package;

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
    c:
    let
      evaluated = evalHm {
        programs.flea = {
          inherit (c) enable portalEnable fileManager1Enable;
        };
      };
      gotFiles = builtins.sort builtins.lessThan (builtins.attrNames evaluated.config.xdg.dataFile);
      gotPkgs = builtins.length evaluated.config.home.packages;
      wantPkgs = if c.enable then 1 else 0;
    in
    assert gotPkgs == wantPkgs;
    assert gotFiles == c.wantDataFiles;
    true;

  customPkg = pkgs.hello;
  overrideEval = evalHm {
    programs.flea = {
      enable = true;
      package = customPkg;
    };
  };
in
assert rustcVersionOf flakePkg == wantRustc;
assert rustcVersionOf overlayPkg == wantRustc;
assert rustcVersionOf hmDefaultPkg == wantRustc;
assert builtins.all checkCombo combos;
assert overrideEval.config.home.packages == [ customPkg ];
{
  ok = true;
  rustc = wantRustc;
  version = flakePkg.version;
  combinations = builtins.length combos;
}
