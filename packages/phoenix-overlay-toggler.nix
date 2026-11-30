{
  lib,
  stdenvNoCC,
  fetchurl,
  sources,
}:

# The static binary the project's CI attaches to each release, so nothing to
# compile here. Source and build: https://github.com/ardishko/phoenix-overlay-toggler
stdenvNoCC.mkDerivation {
  pname = "phoenix-overlay-toggler";
  inherit (sources.toggler) version;

  src = fetchurl { inherit (sources.toggler) url hash; };

  dontUnpack = true;
  installPhase = ''
    runHook preInstall
    install -Dm555 $src $out/bin/phoenix-overlay-toggler
    runHook postInstall
  '';
  # Keep it byte for byte the release: no stripping or patching.
  dontFixup = true;

  meta = {
    description = "Lock, unlock or toggle the Phoenix in-game overlay from a key binding";
    homepage = "https://github.com/ardishko/phoenix-overlay-toggler";
    platforms = [ "x86_64-linux" ];
    mainProgram = "phoenix-overlay-toggler";
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
  };
}
