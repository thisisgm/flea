self:
{ pkgs, ... }:
let
  flea = self.packages.${pkgs.stdenv.hostPlatform.system}.flea;
in
{
  environment.systemPackages = [ flea ];
  environment.pathsToLink = [ "/share/polkit-1/actions" ];
  services.dbus.packages = [ flea ];
  security.polkit.enable = true;
  systemd.packages = [ flea ];

  networking.firewall.interfaces.awdl0 = {
    allowedTCPPorts = [ 8770 ];
    allowedUDPPorts = [ 5353 ];
  };

  environment.etc = {
    "NetworkManager/conf.d/90-flea-airdrop-unmanaged.conf".source =
      "${flea}/lib/NetworkManager/conf.d/90-flea-airdrop-unmanaged.conf";
    "systemd/network/10-flea-awdl0.link".source =
      "${flea}/lib/systemd/network/10-flea-awdl0.link";
  };
}
