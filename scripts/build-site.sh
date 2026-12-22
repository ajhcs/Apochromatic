#!/usr/bin/env bash
# Assemble the fork's static pages without fetching upstream releases.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-$root/target/site}
mkdir -p "$out/screenshots"
cp "$root/site/"*.css "$root/site/"*.ttf "$out/"
cp "$root/crates/apochromatic/assets/fonts/OFL.txt" "$out/RobotoFlex-OFL.txt"
python3 "$root/scripts/site-i18n.py" build "$out"
cp "$root/data/icons/hicolor/scalable/apps/io.github.ajhcs.Apochromatic.svg" "$out/icon.svg"
cp -r "$root/docs/screenshots/." "$out/screenshots/"
