{ sunbird, sunbird-overlay-lock }:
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
    overlayLock = {
      enable = lib.mkEnableOption "sunbird-overlay-lock, for compositors without global shortcuts: the command to bind to keys, and a user service that keeps it connected to the client";
      package = lib.mkOption {
        type = lib.types.package;
        default = sunbird-overlay-lock;
        defaultText = lib.literalExpression "inputs.phoenix.packages.x86_64-linux.sunbird-overlay-lock";
        description = "sunbird-overlay-lock package to install and run.";
      };
    };
  };
  config = lib.mkMerge [
    (lib.mkIf cfg.enable {
      environment.systemPackages = [ cfg.package ];
      # Stop the client from registering its bare binary as the discord:// handler
      # (see packages/sunbird.nix): put our entry at that path in every user's home.
      systemd.user.tmpfiles.rules = [
        "L+ %h/.local/share/applications/${cfg.package.urlHandler} - - - - ${cfg.package}/share/applications/${cfg.package.urlHandler}"
      ];
    })
    (lib.mkIf cfg.overlayLock.enable {
      environment.systemPackages = [ cfg.overlayLock.package ];
      systemd.user.services.sunbird-overlay-lock = {
        description = "Overlay lock/unlock for Sunbird key bindings";
        wantedBy = [ "graphical-session.target" ];
        partOf = [ "graphical-session.target" ];
        after = [ "graphical-session.target" ];
        serviceConfig = {
          ExecStart = "${lib.getExe cfg.overlayLock.package} serve";
          Restart = "on-failure";
          RestartSec = 5;
        };
      };
    })
  ];
}
