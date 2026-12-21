#!/bin/bash

set -euo pipefail
if (( $# > 1 )) || [[ $# == 1 && $1 != --install ]]; then
  echo "Usage: $0 [--install]" >&2
  exit 2
fi

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
icon="$PWD/www/public/momo.png"
cd momo.rs

cargo build --locked --release -p momo --bin momo
binary=target/release/momo
arch=$(lipo -archs "$binary")
pkgid=$(cargo pkgid --locked -p momo)
version=${pkgid##*[@#]}
name="Momo-Post-$version-$arch.dmg"
bundle='Momo Post.app'
bundle_id=io.github.tauseefk.momo

work=$(mktemp -d "$PWD/target/dmg.XXXXXX")
trap 'rm -rf "$work"' EXIT
app="$work/image/$bundle"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$binary" "$app/Contents/MacOS/momo"
# Keep the editor's executable-relative asset lookup inside the signed bundle.
cp -R assets "$app/Contents/Resources/"
cp ../LICENSE "$app/Contents/Resources/LICENSE.txt"
ln -s ../Resources/assets "$app/Contents/MacOS/assets"
ln -s /Applications "$work/image/Applications"

# Package the native build inputs from disk, including local changes, without Git history.
ln -s "$bundle/Contents/Resources/LICENSE.txt" "$work/image/LICENSE.txt"
(
  cd ..
  find momo.rs/{src,crates,tools,tests} -type f \
    \( -name '*.rs' -o -name '*.wgsl' -o -name Cargo.toml \) -print0 |
    COPYFILE_DISABLE=1 tar -czf "$work/image/Momo Post Source.tar.gz" --null -T - \
      LICENSE README.md package-dmg.sh www/public/momo.png \
      momo.rs/{Cargo.toml,Cargo.lock,rust-toolchain.toml,LICENSE,assets,tests/fixtures,tools/momo-storybook/fixtures}
)

iconset="$work/Momo.iconset"
mkdir "$iconset"
for size in 16 32 128 256 512; do
  pixels=$((size * 2))
  sips -z "$size" "$size" "$icon" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  sips -z "$pixels" "$pixels" "$icon" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/Momo.icns"
cp "$app/Contents/Resources/Momo.icns" "$work/image/.VolumeIcon.icns"

plist="$app/Contents/Info.plist"
plutil -create xml1 "$plist"
plutil -insert CFBundleIdentifier -string "$bundle_id" "$plist"
plutil -insert CFBundleName -string 'Momo Post' "$plist"
plutil -insert CFBundleIconFile -string Momo.icns "$plist"
plutil -insert CFBundleExecutable -string momo "$plist"
plutil -insert CFBundlePackageType -string APPL "$plist"
plutil -insert CFBundleShortVersionString -string "$version" "$plist"
plutil -insert CFBundleVersion -string "$version" "$plist"

# Ad-hoc signing needs no Apple account; it does not notarize the app.
codesign --force --sign - "$app"
codesign --verify --strict "$app"
# Finder reads the custom-icon flag from the volume root, not the staging folder.
hdiutil create -quiet -volname 'Momo Post' -srcfolder "$work/image" -fs HFS+ -format UDRW "$work/writable.dmg"
hdiutil attach -quiet -nobrowse -mountpoint "$work/volume" "$work/writable.dmg"
trap 'hdiutil detach -quiet "$work/volume" && rm -rf "$work"' EXIT
SetFile -a C "$work/volume"
hdiutil detach -quiet "$work/volume"
trap 'rm -rf "$work"' EXIT
hdiutil convert -quiet "$work/writable.dmg" -format UDZO -o "$work/$name"
hdiutil verify -quiet "$work/$name"
mv -f "$work/$name" "target/release/$name"
printf 'Created %s\n' "$PWD/target/release/$name"

if [[ ${1:-} != --install ]]; then
  open "target/release/$name"
  exit 0
fi

hdiutil attach -quiet -readonly -nobrowse -mountpoint "$work/volume" "target/release/$name"
trap 'hdiutil detach -quiet "$work/volume" && rm -rf "$work"' EXIT
destination="/Applications/$bundle"
# Replace the entire bundle so upgrades never retain obsolete assets.
(
  stage=$(mktemp -d /Applications/.momo.XXXXXX)
  cleanup() {
    if [[ -d "$stage/previous.app" && ! -e "$destination" ]]; then
      mv "$stage/previous.app" "$destination" || return 1
    fi
    rm -rf "$stage"
  }
  trap cleanup EXIT
  ditto "$work/volume/$bundle" "$stage/$bundle"
  codesign --verify --strict "$stage/$bundle"
  if [[ -e "$destination" || -L "$destination" ]]; then
    if [[ -L "$destination" || $(plutil -extract CFBundleIdentifier raw "$destination/Contents/Info.plist") != "$bundle_id" ]]; then
      printf 'Refusing to replace an unrelated app or link at %s\n' "$destination" >&2
      exit 1
    fi
    mv "$destination" "$stage/previous.app"
  fi
  mv "$stage/$bundle" "$destination"
)
printf 'Installed %s\n' "$destination"
