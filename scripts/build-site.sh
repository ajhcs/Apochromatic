#!/usr/bin/env bash
# Assembles prev's website (prev.run) into OUT: the pages in site/, in
# every language the app speaks, with the latest release's downloads,
# plus the icon and the screenshots, from the repository.
#
#   scripts/build-site.sh [OUT]
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-$root/target/site}

rm -rf "$out"
mkdir -p "$out/screenshots"
# site/. rather than site/*, so .well-known, which Azure checks the
# publisher domain by, comes along.
cp -r "$root"/site/. "$out/"
# The translations go into the pages rather than beside them.
rm -rf "$out/i18n"
# The latest release, whose files fill in the download table; gh needs to
# be signed in, as GH_TOKEN in CI.
release=$(mktemp)
trap 'rm -f "$release"' EXIT
gh api repos/scrambletools/prev/releases/latest >"$release"
python3 "$root/scripts/site-i18n.py" build "$out" "$release"
cp "$root/data/icons/hicolor/scalable/apps/run.prev.svg" "$out/icon.svg"
cp -r "$root/docs/screenshots/." "$out/screenshots/"
echo "Built the site in $out"
