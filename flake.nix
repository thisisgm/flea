{
  description = "Flea: fast, keyboard-first GUI and TUI file manager for Linux";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
      packageFor =
        pkgs:
        let
          rustOverlayPkgs =
            if pkgs ? rust-bin then
              pkgs
            else
              import nixpkgs {
                inherit (pkgs.stdenv.hostPlatform) system;
                overlays = [ (import rust-overlay) ];
              };
          rustToolchain = rustOverlayPkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
          rustPlatform = rustOverlayPkgs.makeRustPlatform {
            cargo = rustToolchain;
            rustc = rustToolchain;
          };
        in
        rustOverlayPkgs.callPackage ./packaging/nix/package.nix {
          inherit rustPlatform;
        };
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = import nixpkgs {
            inherit system;
            overlays = [ (import rust-overlay) ];
          };
          flea = packageFor pkgs;
        in
        {
          inherit flea;
          default = flea;
        }
      );

      overlays.default = final: prev: {
        flea = packageFor prev;
      };

      homeManagerModules = {
        flea = import ./packaging/nix/home-manager.nix self;
        default = self.homeManagerModules.flea;
      };
    };
}
