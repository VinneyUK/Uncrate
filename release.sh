#!/bin/bash
# Builds Uncrate.app, zips it and puts it on GitHub as a release that people can download.
# Usage: bash release.sh           builds the zip in dist/ and publishes it
#        bash release.sh --zip     builds the zip in dist/ and stops there
set -euo pipefail
cd "$(dirname "$0")"

[ "$(uname)" = Darwin ] || { echo "Run this on your Mac." >&2; exit 1; }
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
command -v cargo >/dev/null || { echo "Install Rust first: brew install rust" >&2; exit 1; }

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)"
case "$(uname -m)" in arm64) CHIP="apple-silicon" ;; *) CHIP="intel" ;; esac
ZIP="dist/Uncrate-$VERSION-$CHIP.zip"
APP="dist/Uncrate.app"

export MACOSX_DEPLOYMENT_TARGET=11.0
cargo build --release --locked --features custom-protocol

rm -rf dist
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "${CARGO_TARGET_DIR:-target}/release/uncrate" "$APP/Contents/MacOS/uncrate"
cp app/icons/icon.icns "$APP/Contents/Resources/icon.icns"
cp app/Info.plist "$APP/Contents/Info.plist"
codesign --force --sign - --identifier com.antvincent.uncrate -r='designated => identifier "com.antvincent.uncrate"' "$APP" 2>/dev/null || codesign --force --sign - "$APP"
ditto -c -k --keepParent "$APP" "$ZIP"
rm -rf "$APP"
echo "Made $ZIP"

[ "${1:-}" = "--zip" ] && exit 0

command -v gh >/dev/null || { echo "To publish it, install GitHub's tool and sign in: brew install gh, then gh auth login" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "Commit and push your changes first, so the release matches the code." >&2; exit 1; }
git push

NOTES="Uncrate $VERSION for Macs with $([ "$CHIP" = apple-silicon ] && echo "Apple silicon" || echo "an Intel chip"), macOS 11 or later.

Unzip it and move Uncrate to Applications. This build isn't signed with an Apple developer account, so macOS stops it the first time: open System Settings, Privacy & Security, and choose Open Anyway. The README has the details."

if gh release view "v$VERSION" >/dev/null 2>&1; then
  gh release upload "v$VERSION" "$ZIP" --clobber
else
  gh release create "v$VERSION" "$ZIP" --title "Uncrate $VERSION (beta)" --notes "$NOTES" --prerelease
fi
echo "Published. People can now download it from the Releases page."
