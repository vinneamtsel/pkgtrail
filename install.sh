#!/usr/bin/env bash
# Simple user-local installer for pkgtrail (no sudo required).
# Installs:
#   - Binary:  ~/.local/bin/pkgtrail
#   - Icon:    ~/.local/share/icons/hicolor/512x512/apps/pkgtrail.png
#   - Menu:    ~/.local/share/applications/pkgtrail.desktop
#
# Usage:
#   ./install.sh              Build (if needed) and install for current user
#   ./install.sh --build      Force a fresh release build and install
#   ./install.sh --uninstall  Remove binary, icon, and desktop entry

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="${PKGTRAIL_BIN_DIR:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
ICON_DIR="$DATA_DIR/icons/hicolor/512x512/apps"
APP_DIR="$DATA_DIR/applications"

BIN_PATH="$BIN_DIR/pkgtrail"
ICON_PATH="$ICON_DIR/pkgtrail.png"
DESKTOP_PATH="$APP_DIR/pkgtrail.desktop"

MODE="install"
FORCE_BUILD=0

usage() {
    cat <<'EOF'
pkgtrail user-local installer (no sudo required)

Usage:
  ./install.sh              Build release binary (if needed) and install
  ./install.sh --build      Force a fresh cargo release build, then install
  ./install.sh --uninstall  Remove binary, launcher icon, and .desktop entry
  ./install.sh --help       Show this help message

Installed paths:
  Binary  : ~/.local/bin/pkgtrail
  Icon    : ~/.local/share/icons/hicolor/512x512/apps/pkgtrail.png
  Launcher: ~/.local/share/applications/pkgtrail.desktop
EOF
}

for arg in "$@"; do
    case "$arg" in
        --build|-b)
            FORCE_BUILD=1
            ;;
        --uninstall|-u)
            MODE="uninstall"
            ;;
        --help|-h)
            usage
            exit 0
            ;;
        *)
            echo "Unknown option: $arg" >&2
            echo "Run './install.sh --help' for usage." >&2
            exit 1
            ;;
    esac
done

refresh_desktop_caches() {
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -f -t "$DATA_DIR/icons/hicolor" >/dev/null 2>&1 || true
    fi
}

if [[ "$MODE" == "uninstall" ]]; then
    echo "Removing pkgtrail user-local installation..."
    removed=0
    for path in "$BIN_PATH" "$ICON_PATH" "$DESKTOP_PATH"; do
        if [[ -e "$path" || -L "$path" ]]; then
            rm -f "$path"
            echo "  removed: $path"
            removed=$((removed + 1))
        fi
    done

    refresh_desktop_caches

    if (( removed == 0 )); then
        echo "Nothing to remove (pkgtrail was not installed in $BIN_DIR)."
    else
        echo ""
        echo "Done. Your database ($DATA_DIR/pkgtrail) and config (~/.config/pkgtrail) were kept."
        echo "If you enabled any hooks or the daemon earlier, run 'pkgtrail hook uninstall all' first."
    fi
    exit 0
fi

# Build release binary if missing or requested
RELEASE_BIN="$SCRIPT_DIR/target/release/pkgtrail"
if [[ "$FORCE_BUILD" == "1" || ! -x "$RELEASE_BIN" ]]; then
    if ! command -v cargo >/dev/null 2>&1; then
        echo "Error: 'cargo' not found in PATH. Install Rust from https://rustup.rs first." >&2
        exit 1
    fi
    echo "Building pkgtrail (release)..."
    (cd "$SCRIPT_DIR" && cargo build --release)
fi

if [[ ! -x "$RELEASE_BIN" ]]; then
    echo "Error: release binary not found at $RELEASE_BIN" >&2
    exit 1
fi

# Install binary
install -Dm755 "$RELEASE_BIN" "$BIN_PATH"
echo "  installed binary  : $BIN_PATH"

# Install launcher icon
ICON_SRC="$SCRIPT_DIR/assets/icon-launcher.png"
if [[ ! -f "$ICON_SRC" ]]; then
    ICON_SRC="$SCRIPT_DIR/assets/icon.png"
fi
if [[ -f "$ICON_SRC" ]]; then
    install -Dm644 "$ICON_SRC" "$ICON_PATH"
    echo "  installed icon    : $ICON_PATH"
fi

# Install .desktop launcher entry (uses full Exec path so GUI launchers always find it)
mkdir -p "$APP_DIR"
cat > "$DESKTOP_PATH" <<EOF
[Desktop Entry]
Version=1.0
Type=Application
Name=pkgtrail
GenericName=Software History & Tracker
Comment=Track installed packages, version history, stored data, and app usage
Exec=$BIN_PATH
Icon=pkgtrail
Terminal=true
Categories=System;Utility;ConsoleOnly;
Keywords=packages;pacman;apt;dnf;flatpak;appimage;history;tracker;
StartupNotify=false
EOF
chmod 644 "$DESKTOP_PATH"
echo "  installed launcher: $DESKTOP_PATH"

refresh_desktop_caches

echo ""
echo "pkgtrail is installed! Launch it from your app menu or run:"
echo "  pkgtrail"

case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *)
        echo ""
        echo "Note: $BIN_DIR is not in your PATH yet. Add this to your ~/.bashrc or ~/.zshrc:"
        echo "  export PATH=\"\$HOME/.local/bin:\$PATH\""
        ;;
esac
