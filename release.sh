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
ZIP="dist/Uncrate-$VERSION.zip"
APP="dist/Uncrate.app"

# One app for both kinds of Mac. Homebrew's Rust only builds for the chip it runs on, so the
# two halves are built with rustup, which can build for either.
RUSTUP="$(command -v rustup || true)"
for p in /opt/homebrew/opt/rustup/bin/rustup /usr/local/opt/rustup/bin/rustup; do
  [ -z "$RUSTUP" ] && [ -x "$p" ] && RUSTUP="$p"
done
[ -n "$RUSTUP" ] || { echo "To build for Intel Macs as well, install rustup first: brew install rustup" >&2; exit 1; }
"$RUSTUP" toolchain install stable --profile minimal --no-self-update >/dev/null
"$RUSTUP" target add --toolchain stable aarch64-apple-darwin x86_64-apple-darwin >/dev/null

# rustup's own compiler has to come first, or cargo picks up Homebrew's, which can't build for Intel
RUSTC="$("$RUSTUP" which --toolchain stable rustc)"
export RUSTC PATH="$(dirname "$RUSTC"):$PATH"

export MACOSX_DEPLOYMENT_TARGET=11.0
OUT="${CARGO_TARGET_DIR:-target}"
for CHIP in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --locked --features custom-protocol --target "$CHIP"
done

rm -rf dist
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create "$OUT/aarch64-apple-darwin/release/uncrate" "$OUT/x86_64-apple-darwin/release/uncrate" -output "$APP/Contents/MacOS/uncrate"
lipo -archs "$APP/Contents/MacOS/uncrate" | grep -q x86_64 || { echo "The Intel half is missing from the app." >&2; exit 1; }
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

NOTES="Uncrate $VERSION for any Mac, Apple silicon or Intel, on macOS 11 or later.

Unzip it and move Uncrate to Applications. This build isn't signed with an Apple developer account, so macOS stops it the first time: open System Settings, Privacy & Security, and choose Open Anyway. The README has the details."

if gh release view "v$VERSION" >/dev/null 2>&1; then
  gh release upload "v$VERSION" "$ZIP" --clobber
  # An earlier zip of this version was for one chip only
  for old in apple-silicon intel; do gh release delete-asset "v$VERSION" "Uncrate-$VERSION-$old.zip" --yes >/dev/null 2>&1 || true; done
else
  gh release create "v$VERSION" "$ZIP" --title "Uncrate $VERSION (beta)" --notes "$NOTES" --prerelease
fi
echo "Published. People can now download it from the Releases page."
