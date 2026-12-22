#!/bin/sh
# Builds "Kordus Native.app" and the terminal tools for macOS (universal:
# Apple Silicon + Intel). Run on a Mac with Rust installed:
#   rustup target add aarch64-apple-darwin x86_64-apple-darwin
#   sh packaging/macos/bundle.sh
set -eu
cd "$(dirname "$0")/../.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=dist/macos
rm -rf "$OUT" && mkdir -p "$OUT"

for t in aarch64-apple-darwin x86_64-apple-darwin; do
  MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --target "$t" -p kordus-native -p kordus-cli
done
for b in kordus-native kordus kordus-cli kordusbot; do
  lipo -create -output "$OUT/$b" "target/aarch64-apple-darwin/release/$b" "target/x86_64-apple-darwin/release/$b"
done

APP="$OUT/Kordus Native.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
mv "$OUT/kordus-native" "$APP/Contents/MacOS/kordus-native"
sed "s/VERSION/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"

ICONSET="$OUT/AppIcon.iconset"
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s packaging/macos/icon-1024.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z $d $d packaging/macos/icon-1024.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$ICONSET"

# Ad-hoc signature: required for Apple Silicon. Not notarized, so the first
# launch needs right-click > Open (or System Settings > Privacy & Security).
codesign --force --deep --sign - "$APP"
codesign --force --sign - "$OUT/kordus" "$OUT/kordus-cli" "$OUT/kordusbot"

(cd "$OUT" && ditto -c -k --keepParent "Kordus Native.app" "Kordus-Native-$VERSION-macOS.zip")
(cd "$OUT" && tar czf "kordus-cli-$VERSION-macOS.tar.gz" kordus kordus-cli kordusbot)
echo "Built $OUT/Kordus-Native-$VERSION-macOS.zip and $OUT/kordus-cli-$VERSION-macOS.tar.gz"
