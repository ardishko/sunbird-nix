#!/usr/bin/env nix-shell
#!nix-shell -i bash -p curl jq nix
# Refresh sources.json from upstream. No binaries are stored in the repo, only
# URLs and hashes; Nix downloads everything at build time and compiles nothing.
#
# Phoenix: the latest build on Discord's stable channel, from Discord's own
#          distribution manifest, with the SHA-256 it lists. Stable builds don't
#          expire, unlike the development build Sunbird pins in its discord.json.
#          Nothing is downloaded here.
# Loader:  Sunbird's latest GitHub release, whose libphoenix-linux-x86_64.so must
#          be the loader its site serves (version.json's CRC). Downloaded here
#          only to hash a new release.
# Toggler: the latest release of phoenix-overlay-toggler, whose CI attaches a
#          static binary. Downloaded here only to hash a new release.
#
# Exit code 0 with "unchanged" on stdout means there was nothing to do.
set -euo pipefail
cd "$(dirname "$0")"

site=${SUNBIRD_SITE:-https://assets.sunbird.tools}
repo=${SUNBIRD_REPO:-https://github.com/sunbird-tools/sunbird}
toggler_repo=${TOGGLER_REPO:-https://github.com/ardishko/phoenix-overlay-toggler}
nix() { command nix --extra-experimental-features 'nix-command flakes' "$@"; }

# Tag of a GitHub repository's latest release: releases/latest redirects to it
# (no API, so no rate limit).
latest_tag() {
  curl -fsSI --proto =https "$1/releases/latest" | tr -d '\r' | sed -n 's#^location: .*/releases/tag/##Ip'
}

# --- Phoenix (Discord's package, latest stable build) --------------------------
manifest=https://discord.com/api/updates/distributions/phoenix/manifests/latest
full=$(curl -fsSL --proto =https "$manifest?channel=stable&platform=linux&arch=x64" | jq -ce .full) ||
  { echo "no stable linux-x64 build in Discord's manifest" >&2; exit 1; }
phoenix_ver=$(jq -er '.host_version | map(tostring) | join(".")' <<<"$full")
phoenix_url=$(jq -er .url <<<"$full")
# Only Discord's own package host, like Sunbird's installer.
[[ $phoenix_url == https://*.dl2.discordapp.net/distro/phoenix/* ]] ||
  { echo "unexpected Phoenix URL: $phoenix_url" >&2; exit 1; }
phoenix_hash=$(nix hash convert --hash-algo sha256 --to sri "$(jq -er .package_sha256 <<<"$full")")

# --- Sunbird loader (upstream's build, from its GitHub release) -----------------
versions=$(curl -fsSL --proto =https "$site/version.json")
# discord_loaders maps builds the newest loader no longer runs on to older ones.
if jq -e --arg b "$phoenix_ver" '.discord_loaders[$b]' <<<"$versions" >/dev/null; then
  echo "Sunbird's newest loader doesn't run on Discord $phoenix_ver" >&2
  exit 1
fi
tag=$(latest_tag "$repo")
[[ $tag =~ ^v[0-9]+(\.[0-9]+)+$ ]] || { echo "unexpected Sunbird release: '$tag'" >&2; exit 1; }
loader_ver=${tag#v}
loader_url=$repo/releases/download/$tag/libphoenix-linux-x86_64.so
if [ "$loader_ver" = "$(jq -r '.loader.version // empty' sources.json)" ]; then
  loader_hash=$(jq -r .loader.hash sources.json)
else
  fetched=$(nix store prefetch-file --json "$loader_url")
  loader_hash=$(jq -r .hash <<<"$fetched")
  # CRC-32 as version.json lists it: gzip's trailer holds it, little-endian.
  want=$(jq -er '.loader_crcs["libphoenix-linux-x86_64.so"]' <<<"$versions")
  got=$(gzip -c <"$(jq -r .storePath <<<"$fetched")" | tail -c8 | od -An -N4 -tu4 | tr -d ' ')
  [ "$got" = "$want" ] ||
    { echo "Sunbird $tag's loader isn't the one $site serves (CRC $got, site $want); try again later" >&2; exit 1; }
fi

# --- phoenix-overlay-toggler (static binary from its releases) ----------------
tag=$(latest_tag "$toggler_repo")
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "unexpected phoenix-overlay-toggler release: '$tag'" >&2; exit 1; }
toggler_ver=${tag#v}
toggler_url=$toggler_repo/releases/download/$tag/phoenix-overlay-toggler-x86_64-linux
if [ "$toggler_ver" = "$(jq -r '.toggler.version // empty' sources.json)" ]; then
  toggler_hash=$(jq -r .toggler.hash sources.json)
else
  toggler_hash=$(nix store prefetch-file --json "$toggler_url" | jq -r .hash)
fi

new=$(jq -n \
  --arg pv "$phoenix_ver" --arg pu "$phoenix_url" --arg ph "$phoenix_hash" \
  --arg lv "$loader_ver" --arg lu "$loader_url" --arg lh "$loader_hash" \
  --arg tv "$toggler_ver" --arg tu "$toggler_url" --arg th "$toggler_hash" \
  '{phoenix: {version: $pv, url: $pu, hash: $ph},
    loader: {version: $lv, url: $lu, hash: $lh},
    toggler: {version: $tv, url: $tu, hash: $th}}')

if [ "$new" = "$(jq . sources.json)" ]; then
  echo unchanged
  exit 0
fi

printf '%s\n' "$new" >sources.json
echo "phoenix: $phoenix_ver"
echo "loader:  $loader_ver"
echo "toggler: $toggler_ver"
