#!/bin/sh
# Install NIRUTANK for the current user from the unpacked Linux tarball
# (on NIRUX use `nirux extras install nirutank` instead).
#
#   ./install.sh               install to ~/.local
#   ./install.sh --uninstall   remove the program, menu entry and icon
#                              (settings and campaign progress stay)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin="${HOME}/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
icons="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$bin/nirutank" "$apps/nirutank.desktop" "$icons/nirutank.svg"
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$apps" 2>/dev/null || true
  echo "NIRUTANK removed. Settings, campaign progress and the kept battle stay in ~/.config/nirutank and ~/.local/share/nirutank."
  exit 0
fi
mkdir -p "$bin" "$apps" "$icons"
install -m 755 "$here/nirutank" "$bin/nirutank"
install -m 644 "$here/nirutank.svg" "$icons/nirutank.svg"
sed "s|^Exec=nirutank|Exec=$bin/nirutank|; s|^TryExec=nirutank|TryExec=$bin/nirutank|" \
  "$here/nirutank.desktop" > "$apps/nirutank.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$apps" 2>/dev/null || true
"$bin/nirutank" --version
echo "Installed. Start NIRUTANK from the menu or run: $bin/nirutank"
case ":$PATH:" in *":$bin:"*) ;; *) echo "Note: $bin is not on your PATH." ;; esac
