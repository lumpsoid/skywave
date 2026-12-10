#!/usr/bin/env bash
# Downloads skywaved from a GitHub release, checks it against the release's
# SHA256SUMS, copies it and the systemd user unit over ssh, and runs
# scripts/deploy/install.sh on the device, as deploy.sh does after its build.
# With --local, the device is this machine: no ssh, plain copies.
#   usage: deploy-release.sh [--version <x.y.z>] [--now] [--tui] <ssh-host>|--local
# Without --version, installs the latest release. The device's arch comes from
# `uname -m`. SKYWAVE_REPO (default lumpsoid/skywave) names the GitHub repo.
set -euo pipefail

usage() {
  echo "usage: deploy-release.sh [--version <x.y.z>] [--now] [--tui] <ssh-host>|--local"
}

version=""
now=0
tui=0
local=0
host=""
while [ $# -gt 0 ]; do
  case "$1" in
    --version)
      if [ $# -lt 2 ]; then
        echo "deploy-release.sh: --version needs a value" >&2
        usage >&2
        exit 2
      fi
      version="${2#v}"
      shift 2
      ;;
    --now)
      now=1
      shift
      ;;
    --tui)
      tui=1
      shift
      ;;
    --local)
      local=1
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    -*)
      echo "deploy-release.sh: unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
    *)
      if [ -n "$host" ]; then
        echo "deploy-release.sh: more than one ssh host given" >&2
        usage >&2
        exit 2
      fi
      host="$1"
      shift
      ;;
  esac
done

if [ "$local" -eq 1 ] && [ -n "$host" ]; then
  echo "deploy-release.sh: --local takes no ssh host" >&2
  usage >&2
  exit 2
fi
if [ "$local" -eq 0 ] && [ -z "$host" ]; then
  echo "deploy-release.sh: an ssh host or --local is required" >&2
  usage >&2
  exit 2
fi

if [ "$local" -eq 1 ]; then
  arch=$(uname -m)
else
  arch=$(ssh "$host" uname -m)
fi
case "$arch" in
  x86_64) ;;
  aarch64 | arm64)
    arch=aarch64
    ;;
  *)
    echo "deploy-release.sh: no release build for device arch '$arch'" >&2
    exit 1
    ;;
esac

releases="https://github.com/${SKYWAVE_REPO:-lumpsoid/skywave}/releases"
if [ -z "$version" ]; then
  # /releases/latest redirects to /releases/tag/v<version>; no API token needed.
  latest=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "$releases/latest")
  version="${latest##*/v}"
  if [ -z "$version" ] || [ "$version" = "$latest" ]; then
    echo "deploy-release.sh: cannot find the latest release at $releases" >&2
    exit 1
  fi
fi

name="skywave-$version-$arch-linux"
cache="${XDG_CACHE_HOME:-$HOME/.cache}"
mkdir -p "$cache"
work=$(mktemp -d "$cache/skywave-release.XXXXXX")
trap 'rm -rf "$work"' EXIT

echo "==> downloading $name" >&2
curl -fsSL "$releases/download/v$version/SHA256SUMS" -o "$work/SHA256SUMS"
curl -fL --progress-bar "$releases/download/v$version/$name.tar.gz" -o "$work/$name.tar.gz"

# Only the tarball's own line: SHA256SUMS lists the other assets too.
sum=$(grep -E "^[0-9a-f]{64}  $name\.tar\.gz\$" "$work/SHA256SUMS" || true)
if [ -z "$sum" ]; then
  echo "deploy-release.sh: SHA256SUMS of v$version has no $name.tar.gz" >&2
  exit 1
fi
(cd "$work" && printf '%s\n' "$sum" | sha256sum -c --quiet -)
tar -xzf "$work/$name.tar.gz" -C "$work"
dist="$work/$name"

if [ "$now" -eq 1 ]; then
  pickup=now
else
  pickup=after-work
fi

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)

if [ "$local" -eq 1 ]; then
  echo "==> copying into $HOME" >&2
  mkdir -p "$HOME/.local/bin" "$HOME/.config/systemd/user"
  cp "$dist/skywaved" "$HOME/.local/bin/.skywaved.new"
  cp "$dist/skywaved.service" "$HOME/.config/systemd/user/.skywaved.service.new"
  if [ "$tui" -eq 1 ]; then
    install -m 755 "$dist/skywave-tui" "$HOME/.local/bin/.skywave-tui.new"
    mv -f "$HOME/.local/bin/.skywave-tui.new" "$HOME/.local/bin/skywave-tui"
  fi

  echo "==> installing skywaved $version" >&2
  sh "$root/scripts/deploy/install.sh" "$pickup"
  exit 0
fi

echo "==> uploading to $host" >&2
ssh "$host" 'mkdir -p .local/bin .config/systemd/user'
scp "$dist/skywaved" "$host:.local/bin/.skywaved.new"
scp "$dist/skywaved.service" "$host:.config/systemd/user/.skywaved.service.new"
if [ "$tui" -eq 1 ]; then
  scp "$dist/skywave-tui" "$host:.local/bin/.skywave-tui.new"
  ssh "$host" 'chmod 755 .local/bin/.skywave-tui.new && mv -f .local/bin/.skywave-tui.new .local/bin/skywave-tui'
fi

echo "==> installing skywaved $version" >&2
ssh "$host" sh -s -- "$pickup" < "$root/scripts/deploy/install.sh"
