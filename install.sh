#!/bin/bash
# User-local installation. A managed checkout keeps updates out of your development tree.
set -euo pipefail
umask 077
mode=${1:-install}
case "$mode" in install|--update) ;; *) echo "Usage: install.sh [--update]" >&2; exit 2;; esac
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export GIT_TERMINAL_PROMPT=0
repo=https://github.com/v4rgas/silabro.git
base="$HOME/.local/share/silabro"
src="$base/source"
platform=$(uname -s)
case "$platform" in
    Darwin)
        if ! xcrun --find swiftc >/dev/null 2>&1; then
            if [[ "$mode" == install ]]; then xcode-select --install || true; fi
            echo "Install the Xcode Command Line Tools, then rerun the installer." >&2
            exit 1
        fi
        dest="$HOME/Applications/Silabro.app";;
    Linux)
        dest="$HOME/.local/bin/silabro"
        for cmd in cargo pkg-config yad zenity parec secret-tool xmodmap; do
            command -v "$cmd" >/dev/null || { echo "Missing $cmd. See Linux prerequisites in README.md." >&2; exit 1; }
        done;;
    *) echo "Requires Linux X11 or macOS 13+." >&2; exit 1;;
esac
# A previous tray may invoke this script from its managed Yappr checkout.
legacy="$HOME/.local/share/yappr"
old_repo=https://github.com/v4rgas/yappr.git
if [[ ! -e "$base" && -d "$legacy/source/.git" && -f "$legacy/installed" &&
      ! -e "$legacy/updating" && "$(git -C "$legacy/source" remote get-url origin)" == "$old_repo" ]]; then
    ln -s "$legacy" "$base"
fi
mkdir -p "$base" "$(dirname "$dest")"
if ! mkdir "$base/updating" 2>/dev/null; then echo "An installation is already running." >&2; exit 1; fi
stage=""
cleanup() {
    if [[ -n "$stage" && -d "$stage" ]]; then rm -rf -- "$stage"; fi
    rmdir "$base/updating"
}
trap cleanup EXIT
if [[ ! -d "$src/.git" ]]; then
    [[ "$mode" == install ]] || exit 1
    git clone --single-branch --branch main "$repo" "$src"
fi
cd "$src"
if [[ "$(git remote get-url origin)" == "$old_repo" ]]; then
    git remote set-url origin "$repo"
fi
[[ "$(git remote get-url origin)" == "$repo" && "$(git branch --show-current)" == main ]] || { echo "Unexpected Silabro update source." >&2; exit 1; }
[[ -z "$(git status --porcelain --untracked-files=no)" ]] || { echo "Managed source modified. Update skipped." >&2; exit 1; }
git pull --quiet --ff-only origin main
rev=$(git rev-parse HEAD)
if [[ "$mode" == --update && -e "$dest" && -f "$base/installed" && "$(cat "$base/installed")" == "$rev" ]]; then exit 0; fi
stage=$(mktemp -d "$(dirname "$dest")/.silabro-build.XXXXXXXX")
if [[ "$platform" == Darwin ]]; then
    macos/build.sh "$stage/Silabro.app"
    old="$HOME/Applications/Yappr.app"
    if [[ ! -e "$dest" && -d "$old" && ! -L "$old" &&
          "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$old/Contents/Info.plist")" == com.v4rgas.yappr ]]; then
        mv "$old" "$dest"
        ln -s "$dest" "$old"
    fi
    if [[ -e "$dest" ]]; then
        [[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$dest/Contents/Info.plist")" == com.v4rgas.yappr ]] || exit 1
        mv "$dest" "$stage/old.app"
    fi
    if ! mv "$stage/Silabro.app" "$dest"; then
        if [[ -d "$stage/old.app" ]]; then mv "$stage/old.app" "$dest" || stage=""; fi
        exit 1
    fi
else
    cargo test --quiet --locked
    cargo build --release --locked
    install -s -m755 "${CARGO_TARGET_DIR:-target}/release/silabro" "$stage/silabro"
    mv -f "$stage/silabro" "$dest"
    # Keep existing i3 entries and the old tray's relaunch command working.
    if [[ "$base" -ef "$legacy" && -f "$base/installed" && -f "$HOME/.local/bin/yappr" && ! -L "$HOME/.local/bin/yappr" ]]; then
        ln -s "$dest" "$stage/yappr"
        mv -f "$stage/yappr" "$HOME/.local/bin/yappr"
    fi
fi
printf '%s\n' "$rev" > "$base/installed.tmp"
mv "$base/installed.tmp" "$base/installed"
echo "Installed $dest ($rev)"
# Exit 10 tells the running tray to relaunch once it is idle.
if [[ "$mode" == --update ]]; then exit 10; fi
if [[ "${SILABRO_NO_LAUNCH:-${YAPPR_NO_LAUNCH:-0}}" == 1 ]]; then exit 0; fi
if [[ "$platform" == Darwin ]]; then
    open "$dest"
else
    conf="${XDG_CONFIG_HOME:-$HOME/.config}/i3/config"
    if [[ -f "$conf" ]] && ! grep -qE '\.local/bin/(silabro|yappr)' "$conf"; then
        printf '\n' >> "$conf"
        cat i3.conf >> "$conf"
    fi
    if [[ -n "${DISPLAY:-}" ]]; then
        nohup "$dest" --tray </dev/null > /dev/null 2>&1 &
    fi
fi
