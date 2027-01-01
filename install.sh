#!/usr/bin/env bash
# Simple user-local installer for pkgtrail (no sudo required).
# Works both inside a cloned repo / release tarball AND standalone via curl:
#   curl -fsSL https://raw.githubusercontent.com/vinneamtsel/pkgtrail/main/install.sh | bash
#
# Installs:
#   - Binary:   ~/.local/bin/pkgtrail
#   - Icon:     ~/.local/share/icons/hicolor/512x512/apps/pkgtrail.png
#   - Launcher: ~/.local/share/applications/pkgtrail.desktop

set -euo pipefail

REPO="vinneamtsel/pkgtrail"
BIN_DIR="${PKGTRAIL_BIN_DIR:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
ICON_DIR="$DATA_DIR/icons/hicolor/512x512/apps"
APP_DIR="$DATA_DIR/applications"

BIN_PATH="$BIN_DIR/pkgtrail"
ICON_PATH="$ICON_DIR/pkgtrail.png"
DESKTOP_PATH="$APP_DIR/pkgtrail.desktop"

# Resolve script directory safely even when piped via `curl ... | bash`
SCRIPT_DIR=""
if [[ -n "${BASH_SOURCE[0]:-}" && -f "${BASH_SOURCE[0]}" ]]; then
    SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fi

MODE="install"
FORCE_BUILD=0
FORCE_DOWNLOAD=0
VERSION="latest"
TMP_DIR=""

cleanup() {
    if [[ -n "$TMP_DIR" && -d "$TMP_DIR" ]]; then
        rm -rf "$TMP_DIR"
    fi
}
trap cleanup EXIT

usage() {
    cat <<'EOF'
pkgtrail user-local installer (no sudo required)

Usage:
  ./install.sh                    Install from local build/tarball, or download latest release
  ./install.sh --build            Force a fresh cargo release build, then install
  ./install.sh --download         Download prebuilt binary from GitHub Releases
  ./install.sh --version v0.4.1   Download a specific release tag
  ./install.sh --uninstall        Remove binary, launcher icon, and .desktop entry
  ./install.sh --help             Show this help message

Installed paths:
  Binary  : ~/.local/bin/pkgtrail
  Icon    : ~/.local/share/icons/hicolor/512x512/apps/pkgtrail.png
  Launcher: ~/.local/share/applications/pkgtrail.desktop
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --build|-b)
            FORCE_BUILD=1
            shift
            ;;
        --download|-d)
            FORCE_DOWNLOAD=1
            shift
            ;;
        --version|-v)
            VERSION="${2:?--version requires a tag like v0.4.1}"
            FORCE_DOWNLOAD=1
            shift 2
            ;;
        --uninstall|-u)
            MODE="uninstall"
            shift
            ;;
        --help|-h)
            usage
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            echo "Run 'install.sh --help' for usage." >&2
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

download_release() {
    local arch
    arch="$(uname -m)"
    case "$arch" in
        x86_64|amd64) arch="x86_64" ;;
        *)
            echo "Error: no prebuilt binary for architecture '$arch' yet. Build from source with cargo." >&2
            exit 1
            ;;
    esac

    local archive="pkgtrail-linux-${arch}.tar.gz"
    local base_url
    if [[ "$VERSION" == "latest" ]]; then
        base_url="https://github.com/${REPO}/releases/latest/download"
    else
        base_url="https://github.com/${REPO}/releases/download/${VERSION}"
    fi

    TMP_DIR="$(mktemp -d)"
    echo "Downloading ${archive} (${VERSION})..."
    if command -v curl >/dev/null 2>&1; then
        curl -fL --progress-bar "${base_url}/${archive}" -o "${TMP_DIR}/${archive}"
        curl -fsSL "${base_url}/SHA256SUMS.txt" -o "${TMP_DIR}/SHA256SUMS.txt" 2>/dev/null || true
    elif command -v wget >/dev/null 2>&1; then
        wget -q --show-progress "${base_url}/${archive}" -O "${TMP_DIR}/${archive}"
        wget -q "${base_url}/SHA256SUMS.txt" -O "${TMP_DIR}/SHA256SUMS.txt" 2>/dev/null || true
    else
        echo "Error: need 'curl' or 'wget' to download prebuilt binaries." >&2
        exit 1
    fi

    if [[ -s "${TMP_DIR}/SHA256SUMS.txt" ]] && command -v sha256sum >/dev/null 2>&1; then
        echo "Verifying SHA-256 checksum..."
        (cd "$TMP_DIR" && sha256sum -c --ignore-missing SHA256SUMS.txt)
    fi

    tar -xzf "${TMP_DIR}/${archive}" -C "$TMP_DIR"
    SRC_BIN="${TMP_DIR}/pkgtrail-linux-${arch}/pkgtrail"
    SRC_ICON="${TMP_DIR}/pkgtrail-linux-${arch}/assets/icon-launcher.png"
}

SRC_BIN=""
SRC_ICON=""

if [[ "$FORCE_DOWNLOAD" == "1" ]]; then
    download_release
elif [[ -n "$SCRIPT_DIR" && -x "$SCRIPT_DIR/pkgtrail" && "$FORCE_BUILD" == "0" ]]; then
    # Running from an extracted release tarball
    SRC_BIN="$SCRIPT_DIR/pkgtrail"
    SRC_ICON="$SCRIPT_DIR/assets/icon-launcher.png"
elif [[ -n "$SCRIPT_DIR" && -f "$SCRIPT_DIR/Cargo.toml" ]]; then
    # Running from a local git checkout
    RELEASE_BIN="$SCRIPT_DIR/target/release/pkgtrail"
    if [[ "$FORCE_BUILD" == "1" || ! -x "$RELEASE_BIN" ]]; then
        if command -v cargo >/dev/null 2>&1; then
            echo "Building pkgtrail (release)..."
            (cd "$SCRIPT_DIR" && cargo build --release)
            SRC_BIN="$RELEASE_BIN"
            SRC_ICON="$SCRIPT_DIR/assets/icon-launcher.png"
        else
            echo "cargo not found locally; falling back to prebuilt GitHub Release..."
            download_release
        fi
    else
        SRC_BIN="$RELEASE_BIN"
        SRC_ICON="$SCRIPT_DIR/assets/icon-launcher.png"
    fi
else
    # Piped via `curl ... | bash` outside a repo
    download_release
fi

if [[ ! -x "$SRC_BIN" ]]; then
    echo "Error: pkgtrail binary not found at $SRC_BIN" >&2
    exit 1
fi

# Install binary
install -Dm755 "$SRC_BIN" "$BIN_PATH"
echo "  installed binary  : $BIN_PATH"

# Install launcher icon
if [[ ! -f "$SRC_ICON" && -n "$SCRIPT_DIR" && -f "$SCRIPT_DIR/assets/icon.png" ]]; then
    SRC_ICON="$SCRIPT_DIR/assets/icon.png"
fi
if [[ -f "$SRC_ICON" ]]; then
    install -Dm644 "$SRC_ICON" "$ICON_PATH"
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
Categories=System;Monitor;ConsoleOnly;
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
