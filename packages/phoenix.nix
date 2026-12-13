{
  lib,
  stdenvNoCC,
  appimageTools,
  buildFHSEnv,
  fetchurl,
  runCommand,
  brotli,
  resvg,
  makeDesktopItem,
  sources,
  # Override with an already-unpacked tree (used by tests, or a local build).
  contentsOverride ? null,
}:

let
  pname = "phoenix";
  inherit (sources.phoenix) version;

  # Discord's own package, from its CDN.
  src = fetchurl {
    inherit (sources.phoenix) url hash;
    name = "phoenix-${version}.distro";
  };

  # A brotli-compressed tar, with the app under files/.
  contents =
    if contentsOverride != null then
      contentsOverride
    else
      stdenvNoCC.mkDerivation {
        pname = "${pname}-unpacked";
        inherit version src;
        nativeBuildInputs = [ brotli ];
        dontUnpack = true;
        installPhase = ''
          mkdir -p $out
          brotli -dc <$src | tar -x -C $out --strip-components=1 files
        '';
        # Discord's binaries as shipped: the sandbox provides their libraries.
        dontFixup = true;
      };

  # The package ships no icon: Discord's logo from Simple Icons (CC0), in blurple.
  logo = fetchurl {
    url = "https://raw.githubusercontent.com/simple-icons/simple-icons/16.40.0/icons/discord.svg";
    hash = "sha256-HTZLcsnq8f430XyojNj7VBMI3A87CeKrO4JPOAs0k9U=";
  };
  icons = runCommand "com.discord.libdiscord-icons" { nativeBuildInputs = [ resvg ]; } ''
    dir=$out/share/icons/hicolor
    mkdir -p $dir/scalable/apps $dir/512x512/apps
    sed 's/<svg /<svg fill="#5865F2" /' ${logo} >$dir/scalable/apps/com.discord.libdiscord.svg
    resvg -w 512 -h 512 $dir/scalable/apps/com.discord.libdiscord.svg $dir/512x512/apps/com.discord.libdiscord.png
  '';

  desktopItem = makeDesktopItem {
    name = "com.discord.libdiscord"; # matches the window's app id
    desktopName = "Phoenix";
    comment = "Phoenix desktop client (build ${version})";
    exec = "${pname} %U";
    icon = "${icons}/share/icons/hicolor/512x512/apps/com.discord.libdiscord.png";
    categories = [
      "Network"
      "InstantMessaging"
    ];
    mimeTypes = [ "x-scheme-handler/discord" ];
    startupWMClass = "com.discord.libdiscord";
    startupNotify = true;
  };
in
# The same bubblewrap sandbox appimageTools gives AppImages.
buildFHSEnv (
  appimageTools.defaultFhsEnvArgs
  // {
    inherit pname version;

    # Helpers the Sunbird loader shells out to or dlopens at runtime.
    # libcurl, zenity, gtk3 and xdg-utils already come with the sandbox.
    targetPkgs =
      pkgs:
      appimageTools.defaultFhsEnvArgs.targetPkgs pkgs
      ++ (with pkgs; [
        (python3.withPackages (ps: [ ps.pygobject3 ])) # tray icon
        libayatana-appindicator
        gobject-introspection
        kdePackages.kdialog
        wl-clipboard
        xclip
        xsel
        libnotify
        libva # hardware video decode
        pipewire # Wayland screen sharing
        # In-app video and audio playback (gst-libav: AAC)
        gst_all_1.gstreamer
        gst_all_1.gst-plugins-base
        gst_all_1.gst-plugins-good
        gst_all_1.gst-libav
        glib-networking # TLS for HTTPS video
      ]);

    runScript = "${contents}/bin/discord-phoenix";

    # Sourced inside the bubblewrap sandbox right before the client runs.
    # The sunbird launcher passes the loader as SUNBIRD_PRELOAD so it is only
    # preloaded in here, not into bwrap or the outer wrapper.
    profile = ''
      export GI_TYPELIB_PATH=/usr/lib/girepository-1.0''${GI_TYPELIB_PATH:+:$GI_TYPELIB_PATH}
      export GIO_EXTRA_MODULES=/usr/lib64/gio/modules''${GIO_EXTRA_MODULES:+:$GIO_EXTRA_MODULES}
      export GST_PLUGIN_SYSTEM_PATH_1_0=/usr/lib64/gstreamer-1.0''${GST_PLUGIN_SYSTEM_PATH_1_0:+:$GST_PLUGIN_SYSTEM_PATH_1_0}
      if [ -n "''${SUNBIRD_PRELOAD:-}" ]; then
        export LD_PRELOAD="$SUNBIRD_PRELOAD''${LD_PRELOAD:+:$LD_PRELOAD}"
        unset SUNBIRD_PRELOAD
      fi
    '';

    extraInstallCommands = ''
      mkdir -p $out/share
      cp -r --no-preserve=mode ${icons}/share/icons $out/share/
      install -Dm444 ${desktopItem}/share/applications/*.desktop -t $out/share/applications
    '';

    passthru = { inherit src contents; };

    meta = {
      description = "Discord's desktop client (Phoenix), from Discord's own CDN";
      homepage = "https://discord.com";
      license = lib.licenses.unfree;
      platforms = [ "x86_64-linux" ];
      mainProgram = pname;
      sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
    };
  }
)
