#!/usr/bin/env bash
# Build the Terranos CLAP plugin and install it where hosts look for it.
#
#   ./plugin/bundle.sh            build + install for this user
#   ./plugin/bundle.sh --no-install   build only (bundle in target/bundle)
#
# macOS:  ~/Library/Audio/Plug-Ins/CLAP/Terranos.clap   (a bundle folder)
# Linux:  ~/.clap/Terranos.clap                          (the shared library)
# Windows: build with `cargo build --release -p terranos-clap`, then copy
#          target\release\terranos_clap.dll to
#          C:\Program Files\Common Files\CLAP\Terranos.clap
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release -p terranos-clap --ignore-rust-version
mkdir -p target/bundle
case "$(uname -s)" in
  Darwin)
    B=target/bundle/Terranos.clap
    rm -rf "$B"
    mkdir -p "$B/Contents/MacOS"
    cp target/release/libterranos_clap.dylib "$B/Contents/MacOS/Terranos"
    cat > "$B/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleDevelopmentRegion</key><string>English</string>
  <key>CFBundleExecutable</key><string>Terranos</string>
  <key>CFBundleIdentifier</key><string>audio.terranos.synth</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>Terranos</string>
  <key>CFBundlePackageType</key><string>BNDL</string>
  <key>CFBundleShortVersionString</key><string>0.2.0</string>
  <key>CFBundleVersion</key><string>0.2.0</string>
  <key>CSResourcesFileMapped</key><true/>
</dict></plist>
PLIST
    printf 'BNDL????' > "$B/Contents/PkgInfo"
    # ad-hoc signature so the host will load an unsigned local build
    codesign --force --sign - "$B" >/dev/null 2>&1 || true
    DEST="$HOME/Library/Audio/Plug-Ins/CLAP"
    ;;
  Linux)
    B=target/bundle/Terranos.clap
    cp target/release/libterranos_clap.so "$B"
    DEST="$HOME/.clap"
    ;;
  *)
    echo "On Windows copy target/release/terranos_clap.dll to C:\\Program Files\\Common Files\\CLAP\\Terranos.clap"
    exit 0
    ;;
esac
echo "Built $B"
if [[ "${1:-}" != "--no-install" ]]; then
  mkdir -p "$DEST"
  rm -rf "$DEST/Terranos.clap"
  cp -R "$B" "$DEST/"
  echo "Installed to $DEST/Terranos.clap — rescan plug-ins in your host."
fi
