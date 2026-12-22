#!/usr/bin/env bash
set -euo pipefail

# Local macOS (Apple Silicon + Xcode 27) one-command builder for SideStore unsigned IPA.
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> [1/5] Building Rust portrait vision core (aarch64-apple-ios)..."
rustup target add aarch64-apple-ios
mkdir -p build-libs/ios-arm64
(
  cd rust-core
  IPHONEOS_DEPLOYMENT_TARGET=27.0 cargo build --release --target aarch64-apple-ios
)
cp rust-core/target/aarch64-apple-ios/release/libgomoku_ios_core.a build-libs/ios-arm64/

echo "==> [2/5] Cloning Rapfi 250615 and building ARM64 NEON+DotProd static library..."
if [ ! -d "rapfi-bridge/vendor/rapfi/Rapfi" ]; then
  git clone --depth 1 --branch 250615 https://github.com/dotb1ue/rapfi.git rapfi-bridge/vendor/rapfi
fi
cmake -S rapfi-bridge -B build-rapfi-ios -G Ninja \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_SYSTEM_NAME=iOS \
  -DCMAKE_OSX_ARCHITECTURES=arm64 \
  -DCMAKE_OSX_DEPLOYMENT_TARGET=27.0 \
  -DCMAKE_TRY_COMPILE_TARGET_TYPE=STATIC_LIBRARY \
  -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
  -DBUILD_BRIDGE_TEST=OFF
cmake --build build-rapfi-ios --parallel
cp build-rapfi-ios/librapfi_ios_bridge.a build-libs/ios-arm64/
cp build-rapfi-ios/lz4/liblz4.a build-libs/ios-arm64/
cp build-rapfi-ios/zip/libzip.a build-libs/ios-arm64/

echo "==> [3/5] Checking Rapfi Mix9sVQ weights..."
if [ ! -f "ios-app/Resources/rapfi/config.toml" ]; then
  mkdir -p /tmp/rapfi-weights ios-app/Resources/rapfi
  curl -fL "https://github.com/dotb1ue/rapfi/releases/download/250615/Rapfi-engine.7z" -o /tmp/rapfi-weights/Rapfi-engine.7z
  7z x /tmp/rapfi-weights/Rapfi-engine.7z -o/tmp/rapfi-weights/extracted -y
  rm -f ios-app/Resources/rapfi/.gitkeep
  find /tmp/rapfi-weights/extracted -type f \( -name "config.toml" -o -name "model210901.bin" -o -name "mix9svq*.bin.lz4" \) -exec cp {} ios-app/Resources/rapfi/ \;
fi

echo "==> [4/5] Generating Xcode project & compiling unsigned iOS 27 .app..."
xcodegen generate --spec project.yml
xcodebuild \
  -project GomokuMaster.xcodeproj \
  -scheme GomokuMaster \
  -configuration Release \
  -sdk iphoneos \
  -arch arm64 \
  CODE_SIGNING_ALLOWED=NO \
  CODE_SIGNING_REQUIRED=NO \
  CODE_SIGN_IDENTITY="" \
  DEVELOPMENT_TEAM="" \
  BUILD_DIR="$ROOT_DIR/build-xcode" \
  build

echo "==> [5/5] Packaging dist/GomokuMaster-iOS27-SideStore.ipa..."
rm -rf dist/Payload
mkdir -p dist/Payload
cp -R build-xcode/Release-iphoneos/GomokuMaster.app dist/Payload/
(
  cd dist
  zip -qry GomokuMaster-iOS27-SideStore.ipa Payload
)
echo "Done! Output: $ROOT_DIR/dist/GomokuMaster-iOS27-SideStore.ipa"
