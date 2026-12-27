#!/bin/bash
# Builds Uncrate.app, installs it in /Applications and opens it.
set -euo pipefail
cd "$(dirname "$0")"

[ "$(uname)" = Darwin ] || { echo "Run this on your Mac." >&2; exit 1; }
xcode-select -p >/dev/null 2>&1 || { echo "Install Apple's command line tools first: xcode-select --install" >&2; exit 1; }
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
command -v cargo >/dev/null || { echo "Install Rust first: brew install rust" >&2; exit 1; }

export MACOSX_DEPLOYMENT_TARGET=11.0
cargo build --release --locked --features custom-protocol

APP="/Applications/Uncrate.app"
OLD="$HOME/Applications/Uncrate.app"
[ -w /Applications ] || { echo "Your account can't write to /Applications. Run this as an administrator." >&2; exit 1; }
# Close the running copy
pkill -x uncrate || true
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "${CARGO_TARGET_DIR:-target}/release/uncrate" "$APP/Contents/MacOS/uncrate"
cp app/icons/icon.icns "$APP/Contents/Resources/icon.icns"
cp app/Info.plist "$APP/Contents/Info.plist"
# Signed so that macOS knows each new build as the same app, and keeps what it was allowed
# (Downloads, Documents, Desktop, the NAS) from one build to the next
codesign --force --sign - --identifier com.antvincent.uncrate -r='designated => identifier "com.antvincent.uncrate"' "$APP" 2>/dev/null || codesign --force --sign - "$APP"

# It used to be installed in the Applications folder of your home folder. One copy is enough.
[ -d "$OLD" ] && rm -rf "$OLD" && echo "Removed the old copy from $OLD."

open "$APP"
echo "Installed $APP. Look for the U-shaped crate in your menu bar, or press Option-Shift-Space."
