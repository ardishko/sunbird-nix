{ sunbird, phoenix-overlay-toggler }:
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
    overlayLock = {
      enable = lib.mkEnableOption "phoenix-overlay-toggler, for compositors without global shortcuts: the command to bind to keys, and a user service that keeps it connected to the client";
      package = lib.mkOption {
        type = lib.types.package;
        default = phoenix-overlay-toggler;
        defaultText = lib.literalExpression "inputs.phoenix.packages.x86_64-linux.phoenix-overlay-toggler";
        description = "phoenix-overlay-toggler package to install and run.";
      };
    };
  };
  config = lib.mkMerge [
    (lib.mkIf cfg.enable {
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
    })
    (lib.mkIf cfg.overlayLock.enable {
      home.packages = [ cfg.overlayLock.package ];
      systemd.user.services.phoenix-overlay-toggler = {
        Unit = {
          Description = "Overlay lock/unlock for Sunbird key bindings";
          PartOf = [ "graphical-session.target" ];
          After = [ "graphical-session.target" ];
        };
        Service = {
          ExecStart = "${lib.getExe cfg.overlayLock.package} serve";
          Restart = "on-failure";
          RestartSec = 5;
        };
        Install.WantedBy = [ "graphical-session.target" ];
      };
    })
  ];
}
