#!/usr/bin/env bash
# Prepares a Linux machine to develop the app: checks the system packages,
# installs the pinned Rust toolchain, fetches the dependencies, then builds the
# app and runs it once in the headless session (scripts/sandbox.sh).
# With --check it only reports: no installs, no network, no build.
# Run through the Makefile: `make setup`, `make doctor`.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

check_only=
case ${1:-} in
  "") ;;
  --check) check_only=1 ;;
  *) echo "usage: scripts/setup.sh [--check]" >&2; exit 2 ;;
esac

# rustup otherwise installs the pinned toolchain on any cargo call.
[[ $check_only ]] && export RUSTUP_AUTO_INSTALL=0

failed=0
pacman_pkgs=()
apt_pkgs=()

ok() { printf '  ok       %s\n' "$1"; }
bad() { printf '  MISSING  %s\n' "$1"; failed=1; }

# need cmd|lib NAME PACMAN_PACKAGE APT_PACKAGE
need() {
  local found=
  case $1 in
    cmd) command -v "$2" >/dev/null && found=1 ;;
    lib) pkg-config --exists "$2" 2>/dev/null && found=1 ;;
  esac
  if [[ $found ]]; then
    ok "$2"
  else
    bad "$2"
    pacman_pkgs+=("$3")
    apt_pkgs+=("$4")
  fi
}

echo "system packages"
need cmd cc gcc gcc
need cmd pkg-config pkgconf pkg-config
# The headless session: compositor, capture, keyboard, and jq for its IPC.
need cmd sway sway sway
need cmd grim grim grim
need cmd wtype wtype wtype
need cmd jq jq jq
# What gpui links against; the same list as .github/workflows/ci.yml.
need lib wayland-client wayland libwayland-dev
need lib xkbcommon libxkbcommon libxkbcommon-dev
need lib xkbcommon-x11 libxkbcommon-x11 libxkbcommon-x11-dev
need lib x11-xcb libx11 libx11-xcb-dev
need lib xcb libxcb libxcb1-dev
need lib freetype2 freetype2 libfreetype-dev
need lib fontconfig fontconfig libfontconfig-dev
need lib vulkan vulkan-icd-loader libvulkan-dev
if compgen -G '/usr/share/vulkan/icd.d/*.json' >/dev/null ||
  compgen -G '/etc/vulkan/icd.d/*.json' >/dev/null; then
  ok "vulkan driver"
else
  bad "vulkan driver (your GPU's, or a software one such as lavapipe)"
fi

if ((${#pacman_pkgs[@]})); then
  echo
  if command -v pacman >/dev/null; then
    echo "  install: sudo pacman -S --needed ${pacman_pkgs[*]}"
  elif command -v apt-get >/dev/null; then
    echo "  install: sudo apt-get install ${apt_pkgs[*]}"
  else
    echo "  install the items marked MISSING with your package manager"
  fi
fi

echo
echo "rust"
channel=$(sed -n 's/^channel *= *"\(.*\)"$/\1/p' rust-toolchain.toml)
toolchains=${RUSTUP_HOME:-$HOME/.rustup}/toolchains
have_toolchain() { compgen -G "$toolchains/$channel-*" >/dev/null; }

if ! command -v rustup >/dev/null; then
  bad "rustup (https://rustup.rs)"
else
  ok "rustup"
  # With no arguments it installs what rust-toolchain.toml pins.
  if ! have_toolchain && [[ ! $check_only ]]; then rustup toolchain install || true; fi
  if ! have_toolchain; then
    bad "toolchain $channel (rustup toolchain install)"
  else
    ok "toolchain $channel"
    for tool in fmt clippy; do
      if cargo $tool --version >/dev/null 2>&1; then
        ok "cargo $tool"
      else
        bad "cargo $tool (rustup toolchain install)"
      fi
    done
    [[ $check_only ]] || cargo fetch --locked || true
    if cargo metadata --offline --locked --format-version 1 >/dev/null 2>&1; then
      ok "dependencies"
    else
      bad "dependencies (cargo fetch --locked)"
    fi
  fi
fi

if [[ ! $check_only ]] && ((!failed)); then
  echo
  echo "smoke test"
  pid=target/sandbox/sway.pid
  if [[ -f $pid ]] && kill -0 "$(<"$pid")" 2>/dev/null; then
    echo "  skipped  a sandbox session is already up"
  else
    trap 'scripts/sandbox.sh down >/dev/null 2>&1 || true' EXIT
    echo "  building; the first build takes a few minutes"
    scripts/sandbox.sh launch
    sleep 0.5
    shot=$(scripts/sandbox.sh shot setup)
    if [[ -s $shot ]]; then ok "app ran: $shot"; else bad "screenshot"; fi
  fi
fi

echo
if ((failed)); then
  echo "not ready"
  exit 1
fi
if [[ $check_only ]]; then echo "ready"; else echo "ready: make run, or scripts/sandbox.sh launch"; fi
