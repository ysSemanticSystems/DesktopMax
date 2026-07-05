#!/usr/bin/env bash
# Build DesktopMax as a macOS .app and optionally install to /Applications.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_NAME="DesktopMax"
INSTALL="${1:-}"

green() { printf '\033[0;32m%s\033[0m\n' "$*"; }
yellow() { printf '\033[0;33m%s\033[0m\n' "$*"; }

cd "$ROOT"

if ! command -v cargo >/dev/null 2>&1; then
  echo "Rust (cargo) is required. Install from https://rustup.rs"
  exit 1
fi

if ! cargo tauri --version >/dev/null 2>&1; then
  yellow "Installing Tauri CLI (one-time)…"
  cargo install tauri-cli --version "^2" --locked
fi

cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"

green "Building ${APP_NAME}.app (this may take several minutes on first run)…"
cd crates/app
cargo tauri build

cd "$ROOT"
APP_BUNDLE="$ROOT/target/release/bundle/macos/${APP_NAME}.app"

if [[ ! -d "$APP_BUNDLE" ]]; then
  echo "Could not find built app bundle."
  exit 1
fi

green "Built: $APP_BUNDLE"

if [[ "$INSTALL" == "--install" ]]; then
  DEST="/Applications/${APP_NAME}.app"
  yellow "Installing to $DEST"
  rm -rf "$DEST"
  cp -R "$APP_BUNDLE" "$DEST"
  green "Installed. Open from Applications or Spotlight: ${APP_NAME}"
else
  yellow "To install: $0 --install"
  yellow "Or double-click: $APP_BUNDLE"
  open "$(dirname "$APP_BUNDLE")"
fi
