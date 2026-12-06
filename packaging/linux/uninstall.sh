#!/usr/bin/env bash
set -euo pipefail

rm -f "${HOME}/.local/bin/openmouse"
rm -f "${HOME}/.local/share/applications/io.openmouse.OpenMouse.desktop"
rm -f "${HOME}/.local/share/icons/hicolor/256x256/apps/io.openmouse.OpenMouse.png"

if [ -f /etc/udev/rules.d/60-openmouse.rules ] && command -v sudo >/dev/null 2>&1; then
    sudo rm -f /etc/udev/rules.d/60-openmouse.rules
    sudo udevadm control --reload-rules || true
fi

echo "Uninstalled OpenMouse."
