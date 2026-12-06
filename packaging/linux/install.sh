#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
ICON_DIR="${HOME}/.local/share/icons/hicolor/256x256/apps"

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"
install -m 755 "$SCRIPT_DIR/openmouse" "$BIN_DIR/openmouse"
install -m 644 "$SCRIPT_DIR/io.openmouse.OpenMouse.desktop" "$APP_DIR/io.openmouse.OpenMouse.desktop"
install -m 644 "$SCRIPT_DIR/openmouse.png" "$ICON_DIR/io.openmouse.OpenMouse.png"

echo "Installed binary to $BIN_DIR/openmouse"
echo "Installing USB udev rules to /etc/udev/rules.d/60-openmouse.rules (requires sudo)..."
if command -v sudo >/dev/null 2>&1; then
    sudo install -m 644 "$SCRIPT_DIR/60-openmouse.rules" /etc/udev/rules.d/60-openmouse.rules
    sudo udevadm control --reload-rules
    sudo udevadm trigger --subsystem-match=hidraw --subsystem-match=usb || true
fi

echo "Done. Make sure $BIN_DIR is in your PATH, then launch OpenMouse from your app menu or terminal."
