# phoenix-flake

Phoenix, Discord's new desktop client, straight from Discord's own CDN, plus the Sunbird loader preloaded the same way upstream's `sunbird-linux.sh` does it. Neither is modified, and nothing gets compiled.

## What does this flake contain?

| packages/modules | Description |
| --- | --- |
| `packages.phoenix` | Plain client, `bin/phoenix`: Discord's latest stable build, from Discord's CDN |
| `packages.sunbird-loader` | `libphoenix.so`, upstream's own build from Sunbird's GitHub releases |
| `packages.phoenix-overlay-toggler` | `bin/phoenix-overlay-toggler`, overlay lock/unlock for key bindings (see below), prebuilt static binary from [phoenix-overlay-toggler](https://github.com/ardishko/phoenix-overlay-toggler) |
| `packages.sunbird` (default) | `bin/sunbird`, `bin/sunbird-gate-only`, two desktop entries, loader from the store |
| `packages.sunbird-mutable` | Same, but self-updates the loader into `$XDG_DATA_HOME/sunbird` like upstream, store copy as offline fallback |
| `nixosModules.default` | `programs.sunbird.enable` / `.package`, `programs.sunbird.overlayLock.enable` / `.package` |
| `homeManagerModules.default` | Same for Home Manager, plus `programs.sunbird.defaultLinkHandler` |
| `overlays.default` | Adds all of the above to `pkgs` |

## Usage

```nix
# flake.nix
inputs.phoenix.url = "git+https://github.com/ardishko/sunbird-nix";
```
in a NixOS module:
```nix
imports = [ inputs.phoenix.nixosModules.default ];
programs.sunbird = {
  enable = true;
  # package = inputs.phoenix.packages.x86_64-linux.sunbird-mutable;
  # overlayLock.enable = true; # if your wayland compositor doesnt have the global shortcuts portal 
  };
```

or in Home Manager:
```nix
imports = [ inputs.phoenix.homeManagerModules.default ];
programs.sunbird = {
  enable = true;
  # defaultLinkHandler = true;  # needs xdg.mimeApps.enable = true
  # overlayLock.enable = true; # if your wayland compositor doesnt have the global shortcuts portal 
  };
```

Or just the package, without a module. Add the second part too, or the client takes over link handling again (see Known limits):

```nix
{ inputs, pkgs, ... }:
{
  home.packages = [ inputs.phoenix.packages.${pkgs.stdenv.hostPlatform.system}.sunbird ];
  xdg.dataFile."applications/com.discord.libdiscord.url-handler.desktop" = {
    source = "${inputs.phoenix.packages.${pkgs.stdenv.hostPlatform.system}.sunbird}/share/applications/com.discord.libdiscord.url-handler.desktop";
    force = true;
  };
}
```

To try it without installing anything:

```sh
nix run github:ardishko/sunbird-nix              # Sunbird
nix run github:ardishko/sunbird-nix#gate-only    # access gate only, no plugins
nix run github:ardishko/sunbird-nix#phoenix      # the plain client
```

If flakes aren't enabled on your system, add `--extra-experimental-features 'nix-command flakes'`.

## Overlay without global shortcuts

If your compositor has no global-shortcuts portal, bind these commands to keys in your compositor/window manager's config instead:

```
phoenix-overlay-toggler toggle
```

(This requires you to set `programs.sunbird.overlayLock.enable = true`, which installs the command and keeps it connected in the background. Without the modules, add `packages.phoenix-overlay-toggler` yourself.)

Keep in mind that this feature relies on the [phoenix-overlay-toggler](https://github.com/ardishko/phoenix-overlay-toggler) project, separate from this repository.


## Updating (for fork maintainers)

Nothing binary lives in this repo. `sources.json` holds URLs and hashes; at build time Nix downloads Discord's package, Sunbird's loader and the toggler's binary. Nothing gets compiled.

```sh
./update.sh   # reads Discord's stable manifest + Sunbird's version.json, checks the latest Sunbird and toggler releases, rewrites sources.json if anything changed
```

- Phoenix: the latest build on Discord's stable channel, from Discord's own distribution manifest, with the SHA-256 it lists. Stable builds don't expire, unlike the development build Sunbird recommends in its `discord.json`.

- Loader: the `libphoenix-linux-x86_64.so` Sunbird attaches to its latest GitHub release. The script checks it against the CRC in Sunbird's `version.json`, so the loader always matches the Discord build above. A release's files never change, so the pin keeps working after Sunbird releases again.

- Toggler: the latest release of [phoenix-overlay-toggler](https://github.com/ardishko/phoenix-overlay-toggler). Its CI builds a static binary for each release, and Nix installs that as is, so nothing gets compiled.

- `.github/workflows/update.yml` runs this every 30 minutes, verifies by fetching through Nix, and opens a PR touching only `sources.json`.

- `tests/fake-phoenix.nix` stands in for Discord's package, so you can check the sandbox environment and the preload without downloading the real one.

## How the preload works

The loader (`libphoenix.so`) gets into the client through `LD_PRELOAD`, like with upstream's `sunbird-linux.sh`. What differs is where that variable is set:

1. `sunbird` picks the loader: the copy in the Nix store, or with `sunbird-mutable`, a self-updating copy in `$XDG_DATA_HOME/sunbird` (the store copy is the offline fallback).
2. It passes the loader's path on as `SUNBIRD_PRELOAD` and starts `phoenix`. `sunbird-gate-only` also sets `SUNBIRD_GATE_ONLY=1`: access gate only, no plugins.
3. `phoenix` runs the client in a bubblewrap sandbox, the same one `appimageTools` gives AppImages. Right before the client starts, the sandbox's `/etc/profile` moves `SUNBIRD_PRELOAD` into `LD_PRELOAD`.

Because `LD_PRELOAD` is only set inside the sandbox, the loader is loaded into the client and nothing else: not into bubblewrap, and not into the scripts that start it.

The sandbox also contains what the loader uses at runtime:

| For | Provided by |
| --- | --- |
| Network requests | `libcurl.so.4` |
| Tray icon | Python 3 with PyGObject and Ayatana AppIndicator |
| Plugin file picker | zenity or kdialog |
| Clipboard | wl-copy, xclip, xsel |
| Notifications | notify-send |
| Opening links | xdg-open |

For the client itself, it adds libva (hardware video decoding) and PipeWire (screen sharing on Wayland).

## Known limits

- New Phoenix builds and Sunbird releases only reach you once `update.sh` (or the bot's PR) picks them up. Until then you stay on the previous version, which keeps working.
- Phoenix follows Discord's stable channel, which can be newer than the build Sunbird has tested, so a Sunbird feature may occasionally not apply until Sunbird catches up. Discord's own updater can't replace it either, since it lives in the read-only Nix store.
- Upstream's launcher closes a Phoenix that's already running without Sunbird. This one doesn't, so quit the plain client first.
- "Apply Updates" inside Sunbird can't update the loader in the `sunbird` package, since it lives in the read-only Nix store. Use `sunbird-mutable` if you want that.
- Every time it starts, the client tries to make itself the handler for `discord://` links, pointing them at its bare binary (no sandbox, no Sunbird). Both modules stop this for you. If you only use the package, add the `xdg.dataFile` part from the Usage section.
