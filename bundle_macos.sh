#!/usr/bin/env zsh
set -euo pipefail

cd "$(dirname "$0")"

echo "==> Building GitScylla (release)..."
# Error messages in the program name source files. Without this they would include the home folder
# of whoever builds it. The flags are separated by a character that no path contains.
SEP=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=${HOME}=/build${SEP}--remap-path-prefix=${CARGO_HOME:-${HOME}/.cargo}=/cargo${SEP}--remap-path-prefix=$(pwd)=/gitscylla"
cargo build --release
if grep -qaF "${HOME}/" "target/release/GitScylla"; then
    echo "Error: the program contains the path of your home folder." >&2
    exit 1
fi

APP_NAME="GitScylla"
VERSION="0.1.0"
BUNDLE_DIR="target/release/${APP_NAME}.app"
CONTENTS_DIR="${BUNDLE_DIR}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"
DMG_STAGING="target/release/dmg-staging"
DMG_PATH="target/release/${APP_NAME}.dmg"

rm -rf "${BUNDLE_DIR}" "${DMG_STAGING}" "${DMG_PATH}"
mkdir -p "${MACOS_DIR}" "${RESOURCES_DIR}"

cp "target/release/${APP_NAME}" "${MACOS_DIR}/${APP_NAME}"
chmod +x "${MACOS_DIR}/${APP_NAME}"
cp "assets/${APP_NAME}.icns" "${RESOURCES_DIR}/${APP_NAME}.icns"

cat > "${CONTENTS_DIR}/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>${APP_NAME}</string>
    <key>CFBundleExecutable</key>
    <string>${APP_NAME}</string>
    <key>CFBundleIconFile</key>
    <string>${APP_NAME}</string>
    <key>CFBundleIdentifier</key>
    <string>com.gitscylla.desktop</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>${APP_NAME}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
EOF

echo -n "APPL????" > "${CONTENTS_DIR}/PkgInfo"

echo "==> Ad-hoc code signing ${BUNDLE_DIR}..."
codesign --force --deep --sign - "${BUNDLE_DIR}" 2>/dev/null

echo "==> Creating installable disk image ${DMG_PATH}..."
mkdir -p "${DMG_STAGING}"
cp -R "${BUNDLE_DIR}" "${DMG_STAGING}/"
ln -s /Applications "${DMG_STAGING}/Applications"
if diskutil image --help >/dev/null 2>&1; then
    diskutil image create from --format UDZO --volumeName "${APP_NAME}" "${DMG_STAGING}" "${DMG_PATH}" >/dev/null 2>&1
else
    hdiutil create -volname "${APP_NAME}" -srcfolder "${DMG_STAGING}" -ov -format UDZO "${DMG_PATH}" >/dev/null 2>&1
fi
rm -rf "${DMG_STAGING}"

echo "==> Done!"
echo "    App Bundle: $(pwd)/${BUNDLE_DIR}"
echo "    Disk Image: $(pwd)/${DMG_PATH}"
