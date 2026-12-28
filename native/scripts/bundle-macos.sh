#!/usr/bin/env bash
# Build the release app (or --out <path>) from a release build and sign it for this Mac.
#
#   scripts/bundle-macos.sh [--without-sidecar] [--out <path>]
#
# The sidecar is the Castlabs Electron that plays DRM streams. Without it, streaming services stay
# signed out and the app holds local files and Spotify only. It needs `pnpm install` and
# `pnpm --filter @cadence/desktop build` in the repository first.
# CODESIGN_IDENTITY signs with a certificate instead of an ad-hoc signature.
set -euo pipefail
orig_pwd=$PWD
cd "$(dirname "$0")/.."

without_sidecar=false
out_app=
while [ $# -gt 0 ]; do
  case "$1" in
    --without-sidecar)
      without_sidecar=true
      shift
      ;;
    --out)
      [ $# -ge 2 ] || { echo "--out requires a path" >&2; exit 2; }
      case "$2" in
        /*) out_app=$2 ;;
        *) out_app=$orig_pwd/$2 ;;
      esac
      shift 2
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

desktop=../apps/desktop
identity=${CODESIGN_IDENTITY:--}
name=$(sed -n 's/^pub const NAME: .*= "\(.*\)";/\1/p' crates/ui/src/lib.rs)
: "${name:?Missing display name}"
app=${out_app:-target/$name.app}
resources=$app/Contents/Resources
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

cargo build --profile dist -p cadence-native --no-default-features --features desktop
scripts/build-music-bridge.sh

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$resources"
cp target/dist/cadence-native "$app/Contents/MacOS/cadence"
cp target/music-bridge "$resources/music-bridge"
cp app/icons/icon.icns "$resources/icon.icns"

cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$name</string>
  <key>CFBundleDisplayName</key><string>$name</string>
  <key>CFBundleIdentifier</key><string>dev.cadence.native</string>
  <key>CFBundleExecutable</key><string>cadence</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>$name uses your local network so your phone can control playback.</string>
  <key>NSAudioCaptureUsageDescription</key><string>$name plays Apple Music losslessly through Apple's Music app and needs its sound to play it here.</string>
  <key>NSAppleMusicUsageDescription</key><string>$name plays Apple Music losslessly by queueing songs in Apple's Music app.</string>
  <key>NSBonjourServices</key><array><string>_cadence._tcp</string></array>
</dict>
</plist>
PLIST

if [ "$without_sidecar" != "true" ]; then
  electron=$desktop/node_modules/electron/dist/Electron.app
  [ -d "$electron" ] && [ -f "$desktop/dist/sidecar.cjs" ] || {
    echo "The sidecar is not built. Build $desktop first, or pass --without-sidecar." >&2
    exit 1
  }
  # Castlabs ships a development-only VMP signature, which Apple Music's license server refuses.
  # Sign the source the way dev launches do (cached EVS login, never a prompt), and stop rather
  # than bundle a sidecar that can only fail with a license error.
  node ../scripts/vmp-sign.mjs --auto || true
  node ../scripts/vmp-sign.mjs --check >/dev/null 2>&1 || {
    echo "Electron has no production VMP signature, so DRM playback would be refused." >&2
    echo "Run pnpm vmp:sign (account reauth if EVS asks), or pass --without-sidecar." >&2
    exit 1
  }
  mkdir -p "$resources/sidecar" "$resources/sidecar-electron"
  cp "$desktop/dist/sidecar.cjs" "$desktop/dist/provider-preload.cjs" "$resources/sidecar/"
  # A clone where the disk supports it, so the copy takes no space. Its VMP signature stays valid
  # only as long as nothing inside changes, so it is never signed again here.
  cp -cR "$electron" "$resources/sidecar-electron/" 2>/dev/null || cp -R "$electron" "$resources/sidecar-electron/"
fi

codesign --force --options runtime --sign "$identity" "$resources/music-bridge"
codesign --force --options runtime --entitlements app/entitlements.plist --sign "$identity" "$app"
case "$app" in /*) echo "$app" ;; *) echo "$PWD/$app" ;; esac
