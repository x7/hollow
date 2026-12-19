#!/bin/bash
set -e
cd "$(dirname "$0")/../.."
data=${XDG_DATA_HOME:-$HOME/.local/share}
install -Dm644 app/assets/logo/hollow.svg "$data/icons/hicolor/scalable/apps/hollow.svg"
install -Dm644 packaging/linux/hollow.desktop "$data/applications/hollow.desktop"
sed -i "s|^Exec=.*|Exec=\"$PWD/target/release/hollow\"|" "$data/applications/hollow.desktop"
