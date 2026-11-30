{
  lib,
  rustPlatform,
}:

let
  src = ./sunbird-overlay-lock;
in
rustPlatform.buildRustPackage {
  pname = "sunbird-overlay-lock";
  inherit ((lib.importTOML (src + "/Cargo.toml")).package) version;

  src = lib.fileset.toSource {
    root = src;
    fileset = lib.fileset.unions [
      (src + "/Cargo.toml")
      (src + "/Cargo.lock")
      (src + "/src")
    ];
  };

  cargoLock.lockFile = src + "/Cargo.lock";

  meta = {
    description = "Lock, unlock or toggle the Phoenix in-game overlay from a key binding";
    platforms = lib.platforms.linux;
    mainProgram = "sunbird-overlay-lock";
  };
}
