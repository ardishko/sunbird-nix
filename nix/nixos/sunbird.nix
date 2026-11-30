# NixOS module. flake.nix passes in its own sunbird package as the default.
{ sunbird }:
{ config, lib, ... }:
let
  cfg = config.programs.sunbird;
in
{
  options.programs.sunbird = {
    enable = lib.mkEnableOption "Phoenix with the Sunbird loader";
    package = lib.mkOption {
      type = lib.types.package;
      default = sunbird;
      description = "Sunbird package (set to phoenix for the plain client).";
    };
  };
  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ];
    # Stop the client from registering its bare binary as the discord:// handler
    # (see packages/sunbird.nix): put our entry at that path in every user's home.
    systemd.user.tmpfiles.rules = [
      "L+ %h/.local/share/applications/${cfg.package.urlHandler} - - - - ${cfg.package}/share/applications/${cfg.package.urlHandler}"
    ];
  };
}
