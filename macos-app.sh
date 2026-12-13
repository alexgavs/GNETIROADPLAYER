#!/bin/sh
# Builds "target/JDR Player.app" (universal, ad-hoc signed). CI uses the same script.
# Usage: ./macos-app.sh [path/to/jdr-player]   (default: build both architectures)
set -eu
cd "$(dirname "$0")"
app="target/JDR Player.app"
bin=${1:-}
if [ -z "$bin" ]; then
  rustup target add x86_64-apple-darwin aarch64-apple-darwin
  cargo build --release --locked --target x86_64-apple-darwin --target aarch64-apple-darwin
  bin=target/universal-jdr-player
  lipo -create target/*-apple-darwin/release/jdr-player -output "$bin"
fi
for arch in arm64 x86_64; do lipo "$bin" -verify_arch "$arch"; done
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$bin" "$app/Contents/MacOS/jdr-player"
cat > "$app/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>JDR Player</string>
<key>CFBundleIdentifier</key><string>io.github.gnetiroadplayer</string>
<key>CFBundleExecutable</key><string>jdr-player</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.2.0</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSRemovableVolumesUsageDescription</key><string>Finds dashcam recordings on the memory card.</string>
</dict></plist>
EOF
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "$app"
