# phoenix-flake

Phoenix (desktop build 2233, AppImage) wrapped with `appimageTools`, plus the Sunbird loader preloaded the same way upstream's `sunbird-linux.sh` does it. The AppImage itself is never modified.

## What does this flake contain?

| packages/modules | Description |
| --- | --- |
| `packages.phoenix` | Plain client, `bin/phoenix` |
| `packages.sunbird-loader` | `libphoenix.so`, built from source at a pinned commit |
| `packages.sunbird-overlay-lock` | `bin/sunbird-overlay-lock`, overlay lock/unlock for key bindings (see below), built from `packages/sunbird-overlay-lock` |
| `packages.sunbird` (default) | `bin/sunbird`, `bin/sunbird-gate-only`, `bin/sunbird-overlay-lock`, two desktop entries, loader from the store |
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
  # overlayLock = true; # if your wayland compositor doesnt have the global shortcuts portal 
  };
```

or in Home Manager:
```nix
imports = [ inputs.phoenix.homeManagerModules.default ];
programs.sunbird = {
  enable = true;
  # defaultLinkHandler = true;  # needs xdg.mimeApps.enable = true
  # overlayLock = true; # if your wayland compositor doesnt have the global shortcuts portal 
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
sunbird-overlay-lock toggle
```

(This requires you also have `programs.sunbird.enable = true` and `programs.sunbird.overlayLock = true` set)

Keep in mind that this feature relies on the `sunbird-overlay-lock` project, seperate from this repository.


## Updating (for fork maintainers)

Nothing binary lives in this repo. `sources.json` holds URLs, a commit and hashes; at build time Nix downloads the AppImage and builds the loader from source.

```sh
./update.sh   # scrapes sunbird.tools + version.json, rewrite sources.json if anything changed
```

- Phoenix: build number, URL and SHA-256 come from the sunbird.tools page. The file itself comes from a separate mirror, so Nix checks one source against the other.

- Loader: built from source. `version.json` names each release as `<UTC date>-<short commit>`; the script pins that commit plus the source and dependency hashes. A commit never changes, so the pin keeps building after upstream releases again.

- `.github/workflows/update.yml` runs this every 2 hours, verifies by fetching through Nix, and opens a PR touching only `sources.json`.

## How the preload works

The loader (`libphoenix.so`) gets into the client through `LD_PRELOAD`, like with upstream's `sunbird-linux.sh`. What differs is where that variable is set:

1. `sunbird` picks the loader: the copy in the Nix store, or with `sunbird-mutable`, a self-updating copy in `$XDG_DATA_HOME/sunbird` (the store copy is the offline fallback).
2. It passes the loader's path on as `SUNBIRD_PRELOAD` and starts `phoenix`. `sunbird-gate-only` also sets `SUNBIRD_GATE_ONLY=1`: access gate only, no plugins.
3. `phoenix` runs the AppImage in a bubblewrap sandbox. Right before the client starts, the sandbox's `/etc/profile` moves `SUNBIRD_PRELOAD` into `LD_PRELOAD`.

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

- A new upstream release only reaches you after `update.sh` (or the bot's PR) pins it; until then you keep the previous, still-building version.
- Upstream's launcher kills an already running Phoenix that was started without Sunbird. This one does not: quit the plain client first.
- In-app "Apply Updates" in Sunbird cannot replace the store copy in `pinned` mode. Use `sunbird-mutable` if you want that.
- The client registers itself as the link handler on every launch, writing its own URL-handler entry into `~/.local/share/applications` that points at its bare binary (no sandbox, no loader) and resetting `mimeapps.list`. Both modules put their own file at that path, which makes the client leave it alone. With just the package, add the `xdg.dataFile` lines shown under Use.
- `tests/fake-appimage.nix` is a stand-in AppRun used to check the env and preload path without the real AppImage.
