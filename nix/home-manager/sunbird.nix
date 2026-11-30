# Home Manager module. flake.nix passes in its own sunbird package as the default.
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
      defaultText = lib.literalExpression "inputs.phoenix.packages.x86_64-linux.sunbird";
      description = "Sunbird package (sunbird-mutable for a self-updating loader, phoenix for the plain client).";
    };
    defaultLinkHandler = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Open discord:// links with Sunbird. Needs xdg.mimeApps.enable, which makes
        Home Manager manage ~/.config/mimeapps.list.
      '';
    };
  };
  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];
    # Stop the client from registering its bare binary as the discord:// handler
    # (see packages/sunbird.nix). force: replaces the copy the client already wrote.
    xdg.dataFile."applications/${cfg.package.urlHandler}" = {
      source = "${cfg.package}/share/applications/${cfg.package.urlHandler}";
      force = true;
    };
    xdg.mimeApps.defaultApplications = lib.mkIf cfg.defaultLinkHandler {
      "x-scheme-handler/discord" = [ "com.discord.libdiscord.desktop" ];
    };
    assertions = [
      {
        assertion = cfg.defaultLinkHandler -> config.xdg.mimeApps.enable;
        message = "programs.sunbird.defaultLinkHandler needs xdg.mimeApps.enable = true.";
      }
    ];
  };
}
