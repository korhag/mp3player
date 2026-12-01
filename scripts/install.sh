#!/usr/bin/env bash
# ------------------------------------------------------------
# Script: install.sh
# Purpose: Installs build dependencies, builds the release
#          player, and registers it for the current Linux user.
#          No root is required for the app itself. Package
#          installs still use sudo, and only after a prompt.
#
# Usage:
#   bash scripts/install.sh [--no-prompt] [--default-app]
#
# Re-run the script to upgrade an existing install.
# --from-app is the in-app upgrade: no questions, then reopen Soundkeep.
# Keep the MIME list in sync with EXTENSIONS in src/config.rs.
# ------------------------------------------------------------

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
NO_PROMPT=0
SET_DEFAULT=0
FROM_APP=0
UNINSTALL=0
DELETE_DATA=0

if [[ "$(basename "${BASH_SOURCE[0]}")" == "uninstall-soundkeep" ]]; then
    UNINSTALL=1
fi

for arg in "$@"; do
    case "$arg" in
        --no-prompt) NO_PROMPT=1 ;;
        --default-app) SET_DEFAULT=1 ;;
        --from-app) FROM_APP=1; NO_PROMPT=1 ;;
        --uninstall) UNINSTALL=1 ;;
        --delete-data) DELETE_DATA=1 ;;
        --help)
            echo "Usage: bash scripts/install.sh [--no-prompt] [--default-app]"
            echo "Linux removal: ~/.local/bin/uninstall-soundkeep [--no-prompt] [--delete-data]"
            exit 0 ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 1
            ;;
    esac
done

# A failed upgrade started from the app should leave the terminal
# open long enough to read the error.
if [[ "$FROM_APP" -eq 1 ]]; then
    on_from_app_exit() {
        local status=$?
        if [[ "$status" -ne 0 && -t 0 ]]; then
            echo
            echo "Install failed. Press Enter to close."
            read -r _ || true
        fi
    }
    trap on_from_app_exit EXIT
fi

ask_yes() {
    local prompt="$1"
    if [[ "$NO_PROMPT" -eq 1 ]]; then
        return 1
    fi
    local answer
    read -r -p "$prompt [y/N] " answer || true
    [[ "$answer" =~ ^[yY] ]]
}

DATA_HOME="${SOUNDKEEP_INSTALL_DATA_HOME:-${XDG_DATA_HOME:-$HOME/.local/share}}"
[[ "$DATA_HOME" == /* ]] || DATA_HOME="$HOME/.local/share"
BIN="$HOME/.local/bin/soundkeep"
HELPER="$HOME/.local/bin/uninstall-soundkeep"
DESKTOP="$DATA_HOME/applications/soundkeep.desktop"
ICON="$DATA_HOME/soundkeep-install/soundkeep.png"

if [[ "$UNINSTALL" -eq 1 ]]; then
    if [[ "$(uname -s)" != "Linux" ]]; then
        echo "On macOS, remove Soundkeep.app from ~/Applications in Finder." >&2
        exit 1
    fi
    data_dir=""
    if [[ -x "$BIN" ]]; then
        data_dir="$(XDG_DATA_HOME="$DATA_HOME" "$BIN" --print-data-dir 2>/dev/null || true)"
    fi
    [[ -n "$data_dir" ]] || data_dir="$DATA_HOME/soundkeep"
    if [[ "$data_dir" != /* || "$data_dir" == / || "$data_dir" == "$HOME" || "$data_dir" == "$DATA_HOME" ]]; then
        echo "Cannot safely identify the Soundkeep data directory: $data_dir" >&2
        exit 1
    fi
    if [[ -d "$data_dir" && "$DELETE_DATA" -eq 0 ]] && ask_yes "Delete playlists, settings, and downloads in $data_dir?"; then
        DELETE_DATA=1
    fi
    rm -f "$BIN" "$DESKTOP" "$ICON" "$HELPER" "$HOME/.local/share/icons/hicolor/256x256/apps/soundkeep.png"
    rmdir "$DATA_HOME/soundkeep-install" 2>/dev/null || true
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$DATA_HOME/applications" || true
    fi
    if [[ "$DELETE_DATA" -eq 1 && -d "$data_dir" ]]; then
        rm -rf -- "$data_dir"
        echo "Deleted Soundkeep data: $data_dir"
    else
        echo "Kept Soundkeep data: $data_dir"
    fi
    echo "Soundkeep was removed."
    exit 0
fi

need_pkg_config() {
    if ! command -v pkg-config >/dev/null 2>&1; then
        return 0
    fi
    pkg-config --exists alsa \
        && pkg-config --exists xkbcommon \
        && pkg-config --exists fontconfig \
        || return 0
    return 1
}

install_packages() {
    local packages=("$@")
    if command -v apt-get >/dev/null 2>&1; then
        sudo apt-get update
        sudo apt-get install -y "${packages[@]}"
    elif command -v dnf >/dev/null 2>&1; then
        sudo dnf install -y "${packages[@]}"
    elif command -v pacman >/dev/null 2>&1; then
        sudo pacman -S --needed --noconfirm "${packages[@]}"
    elif command -v zypper >/dev/null 2>&1; then
        sudo zypper install -y "${packages[@]}"
    else
        echo "Could not detect apt, dnf, pacman, or zypper." >&2
        echo "Install these packages yourself, then rerun: ${packages[*]}" >&2
        exit 1
    fi
}

# ------------------------------------------------------------
# Function: close_running_player
# Purpose: The running copy keeps the old program in memory.
#          An upgrade started from the app replaces it.
# ------------------------------------------------------------
close_running_player() {
    if [[ "$FROM_APP" -ne 1 ]]; then
        return 0
    fi
    if ! command -v pgrep >/dev/null 2>&1; then
        return 0
    fi
    if pgrep -x soundkeep >/dev/null 2>&1; then
        echo "Closing Soundkeep so the new version can replace it..."
        pkill -x soundkeep || true
        sleep 0.5
    fi
}

# ------------------------------------------------------------
# Function: install_macos
# Purpose: Builds a per-user app bundle so the Dock and
#          Launchpad launch the new copy.
# ------------------------------------------------------------
install_macos() {
    echo "Soundkeep install"
    echo "Project: $ROOT"
    if ! command -v cargo >/dev/null 2>&1 && [[ -f "$HOME/.cargo/env" ]]; then
        # shellcheck disable=SC1091
        source "$HOME/.cargo/env"
    fi
    if ! command -v cargo >/dev/null 2>&1; then
        echo "Rust (cargo) was not found." >&2
        echo "Install Rust from https://rustup.rs and run this script again." >&2
        exit 1
    fi

    echo "Building release binary..."
    (cd "$ROOT" && cargo build --release)

    local version="0.1.0"
    if [[ -f "$ROOT/Cargo.toml" ]]; then
        version="$(grep -m1 '^version' "$ROOT/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
    fi

    local app="$HOME/Applications/Soundkeep.app"
    mkdir -p "$HOME/Applications"
    local stage
    stage="$(mktemp -d "$HOME/Applications/.soundkeep.XXXXXXXX")"
    local bundle="$stage/Soundkeep.app"
    mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
    cp "$BUILT_BINARY" "$bundle/Contents/MacOS/soundkeep"
    chmod 755 "$bundle/Contents/MacOS/soundkeep"
    cat > "$bundle/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Soundkeep</string>
  <key>CFBundleDisplayName</key><string>Soundkeep</string>
  <key>CFBundleIdentifier</key><string>app.soundkeep.player</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleExecutable</key><string>soundkeep</string>
  <key>CFBundleIconFile</key><string>soundkeep.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
    local iconset="$stage/soundkeep.iconset"
    mkdir -p "$iconset"
    local size
    for size in 16 32 128 256 512; do
        sips -z "$size" "$size" "$ROOT/assets/icon.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
        sips -z "$((size * 2))" "$((size * 2))" "$ROOT/assets/icon.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil -c icns "$iconset" -o "$bundle/Contents/Resources/soundkeep.icns"
    close_running_player
    if [[ -e "$app" ]]; then
        mv "$app" "$stage/previous.app"
    fi
    if ! mv "$bundle" "$app"; then
        [[ ! -e "$stage/previous.app" ]] || mv "$stage/previous.app" "$app"
        echo "Could not install the app bundle." >&2
        exit 1
    fi
    rm -rf "$stage"
    local lsregister="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
    if [[ -x "$lsregister" ]]; then
        "$lsregister" -f "$app" || true
    fi
    echo
    echo "Installed Soundkeep ${version} to $app"
    if [[ "$FROM_APP" -eq 1 ]]; then
        echo "Opening Soundkeep..."
        open "$app"
    fi
}

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
[[ "$TARGET_DIR" == /* ]] || TARGET_DIR="$ROOT/$TARGET_DIR"
BUILT_BINARY="$TARGET_DIR/release/soundkeep"

if [[ "$(uname -s)" == "Darwin" ]]; then
    install_macos
    exit 0
fi

if [[ "$(uname -s)" != "Linux" ]]; then
    echo "This installer supports Linux and macOS." >&2
    exit 1
fi

echo "Soundkeep install"
echo "Project: $ROOT"

if need_pkg_config; then
    packages=()
    if command -v apt-get >/dev/null 2>&1; then
        packages=(pkg-config libasound2-dev libxkbcommon-dev libwayland-dev libfontconfig1-dev build-essential)
    elif command -v dnf >/dev/null 2>&1; then
        packages=(pkgconf-pkg-config alsa-lib-devel wayland-devel libxkbcommon-devel fontconfig-devel gcc)
    elif command -v pacman >/dev/null 2>&1; then
        packages=(pkgconf alsa-lib wayland libxkbcommon fontconfig base-devel)
    elif command -v zypper >/dev/null 2>&1; then
        packages=(pkg-config alsa-devel wayland-devel libxkbcommon-devel fontconfig-devel gcc)
    fi
    echo "Missing build packages: ${packages[*]}"
    if [[ "$NO_PROMPT" -eq 1 ]]; then
        echo "Re-run without --no-prompt to install them, or install them yourself." >&2
        exit 1
    fi
    if ask_yes "Install those packages with sudo?"; then
        install_packages "${packages[@]}"
    else
        echo "Build dependencies are required. Stopped." >&2
        exit 1
    fi
fi

if ! command -v cargo >/dev/null 2>&1 && [[ -f "$HOME/.cargo/env" ]]; then
    # shellcheck disable=SC1091
    source "$HOME/.cargo/env"
fi
if ! command -v cargo >/dev/null 2>&1; then
    echo "Rust (cargo) was not found."
    if [[ "$NO_PROMPT" -eq 1 ]] || ! ask_yes "Install Rust with rustup?"; then
        echo "Install Rust from https://rustup.rs and run this script again." >&2
        exit 1
    fi
    curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y
    # shellcheck disable=SC1090
    source "$HOME/.cargo/env"
fi

echo "Building release binary..."
(cd "$ROOT" && cargo build --release)

mkdir -p \
    "$HOME/.local/bin" \
    "$DATA_HOME/applications" \
    "$DATA_HOME/soundkeep-install"

staged_bin="$(mktemp "$HOME/.local/bin/.soundkeep.XXXXXXXX")"
install -m 755 "$BUILT_BINARY" "$staged_bin"
close_running_player
mv -f "$staged_bin" "$BIN"
install -m 644 "$ROOT/assets/icon.png" "$ICON"

# Desktop Entry values are not shell commands. Escape their reserved characters.
desktop_exec="$BIN"
desktop_exec="${desktop_exec//\\/\\\\\\\\}"
desktop_exec="${desktop_exec//\"/\\\\\"}"
desktop_exec="${desktop_exec//\$/\\\\\$}"
desktop_exec="${desktop_exec//\`/\\\\\`}"
desktop_exec="${desktop_exec//%/%%}"
desktop_icon="${ICON//\\/\\\\}"
desktop_icon="${desktop_icon//$'\n'/\\n}"
while IFS= read -r line || [[ -n "$line" ]]; do
    line="${line%$'\r'}"
    case "$line" in
        Exec=*) printf 'Exec="%s" %%F\n' "$desktop_exec" ;;
        Icon=*) printf 'Icon=%s\n' "$desktop_icon" ;;
        *) printf '%s\n' "$line" ;;
    esac
done < "$ROOT/packaging/linux/soundkeep.desktop" > "$DESKTOP"

# Embed the installation data path so removal works even if XDG_DATA_HOME changes.
{
    printf '#!/usr/bin/env bash\nexport SOUNDKEEP_INSTALL_DATA_HOME=%q\n' "$DATA_HOME"
    tail -n +2 "${BASH_SOURCE[0]}"
} > "$HELPER"
chmod 755 "$HELPER"
rm -f "$HOME/.local/share/icons/hicolor/256x256/apps/soundkeep.png"
if [[ "$DESKTOP" != "$HOME/.local/share/applications/soundkeep.desktop" ]]; then
    rm -f "$HOME/.local/share/applications/soundkeep.desktop"
fi

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$DATA_HOME/applications" || true
fi
# A failed rebuild is not an install error. GTK still finds the icon
# by scanning the folder. The shared hicolor theme often cannot be
# cached because other apps install icons whose names contain spaces.
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" >/dev/null 2>&1 || true
fi

case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *)
        echo "Add this to your shell profile if it is not already there:"
        echo "  export PATH=\"\$HOME/.local/bin:\$PATH\""
        ;;
esac

if [[ "$SET_DEFAULT" -eq 0 ]] && [[ "$NO_PROMPT" -eq 0 ]]; then
    if ask_yes "Make Soundkeep the default player for these audio types?"; then
        SET_DEFAULT=1
    fi
fi

if [[ "$SET_DEFAULT" -eq 1 ]] && command -v xdg-mime >/dev/null 2>&1; then
    mime_types=(
        audio/mpeg audio/mp3 audio/flac audio/x-flac audio/ogg audio/vorbis
        audio/x-vorbis+ogg audio/opus audio/x-opus+ogg audio/wav audio/x-wav
        audio/aac audio/mp4 audio/x-m4a audio/aiff audio/x-aiff
    )
    for mime in "${mime_types[@]}"; do
        xdg-mime default soundkeep.desktop "$mime" || true
    done
fi

echo
echo "Installed Soundkeep to $HOME/.local/bin/soundkeep"
echo "Open it from the application menu, or right-click an audio file and choose Open with."
printf 'To remove it, run: %q\n' "$HELPER"

if [[ "$FROM_APP" -eq 1 ]]; then
    echo "Opening Soundkeep..."
    nohup "$HOME/.local/bin/soundkeep" >/dev/null 2>&1 &
fi
