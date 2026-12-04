#!/usr/bin/env bash
# Build Terranos as CLAP + VST3 (+ AU on macOS) with clap-wrapper, and install
# them where hosts look for plugins.
#
#   ./plugin/build-formats.sh               build + install for this user
#   ./plugin/build-formats.sh --no-install  build only (bundles in target/wrapper/plugins)
#
# Needs: Rust, CMake 3.21+, a C++ compiler (Xcode command-line tools on macOS),
# git, and network access the first time (clap-wrapper fetches the CLAP, VST3
# and AudioUnit SDKs). For the CLAP alone, plugin/bundle.sh is quicker.
#
# Windows: run the two cmake commands below from a Developer PowerShell, then copy
#   target\wrapper\plugins\VST3\Terranos.vst3 to C:\Program Files\Common Files\VST3
#   target\wrapper\plugins\CLAP\Terranos.clap to C:\Program Files\Common Files\CLAP
set -euo pipefail
cd "$(dirname "$0")/.."

case "$(uname -s)" in
  Darwin) FORMATS="CLAP;VST3;AUV2" ;;
  *)      FORMATS="CLAP;VST3" ;;
esac
GEN=()
command -v ninja >/dev/null 2>&1 && GEN=(-G Ninja)

cmake -S plugin/wrapper -B target/wrapper "${GEN[@]}" -DCMAKE_BUILD_TYPE=Release -DTERRANOS_FORMATS="$FORMATS"
cmake --build target/wrapper --config Release

OUT=target/wrapper/plugins
echo
echo "Built:"
ls -d "$OUT"/Terranos.* | sed 's/^/  /'

[[ "${1:-}" == "--no-install" ]] && exit 0

install_to() { # bundle destination-folder
  mkdir -p "$2"
  rm -rf "$2/$(basename "$1")"
  cp -R "$1" "$2/"
  echo "  $2/$(basename "$1")"
}

echo "Installed:"
case "$(uname -s)" in
  Darwin)
    P="$HOME/Library/Audio/Plug-Ins"
    for b in "$OUT/Terranos.clap" "$OUT/Terranos.vst3" "$OUT/Terranos.component"; do
      # ad-hoc signature so hosts load an unsigned local build
      codesign --force --deep --sign - "$b" >/dev/null 2>&1 || true
    done
    install_to "$OUT/Terranos.clap" "$P/CLAP"
    install_to "$OUT/Terranos.vst3" "$P/VST3"
    install_to "$OUT/Terranos.component" "$P/Components"
    # make macOS notice the new Audio Unit
    killall -9 AudioComponentRegistrar >/dev/null 2>&1 || true
    echo
    echo "Check the Audio Unit with:  auval -v aumu Trns Trrn"
    ;;
  *)
    install_to "$OUT/Terranos.clap" "$HOME/.clap"
    install_to "$OUT/Terranos.vst3" "$HOME/.vst3"
    ;;
esac
echo "Rescan plug-ins in your host."
