{
  lib,
  stdenvNoCC,
  fetchurl,
  sources,
}:

# Upstream's own build, from the files Sunbird attaches to each GitHub release.
# A release's files never change, so the pin keeps working after Sunbird releases
# again, and there is nothing to compile.
stdenvNoCC.mkDerivation {
  pname = "sunbird-loader";
  inherit (sources.loader) version;

  src = fetchurl { inherit (sources.loader) url hash; };

  dontUnpack = true;
  installPhase = ''
    runHook preInstall
    install -Dm555 $src $out/lib/libphoenix.so
    runHook postInstall
  '';
  # Preloaded into the client exactly as upstream ships it.
  dontFixup = true;

  meta = {
    description = "Sunbird plugin runtime / access-gate loader for Phoenix";
    homepage = "https://github.com/sunbird-tools/sunbird";
    license = lib.licenses.eupl12;
    platforms = [ "x86_64-linux" ];
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
  };
}
