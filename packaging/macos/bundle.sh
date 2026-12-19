#!/bin/sh
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
bin=${1:-$root/target/release/hollow}
app=$root/dist/Hollow.app
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
icons=$(mktemp -d)/hollow.iconset

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$icons"
cp "$bin" "$app/Contents/MacOS/hollow"
sed "s/@VERSION@/$version/" "$root/packaging/macos/Info.plist" > "$app/Contents/Info.plist"

for size in 16 32 128 256 512; do
    sips -z $size $size "$root/packaging/macos/hollow.png" --out "$icons/icon_${size}x${size}.png" > /dev/null
    sips -z $((size * 2)) $((size * 2)) "$root/packaging/macos/hollow.png" --out "$icons/icon_${size}x${size}@2x.png" > /dev/null
done

iconutil -c icns "$icons" -o "$app/Contents/Resources/hollow.icns"
codesign --force --sign - "$app"
