#!/usr/bin/env bash
# Fetch deterministic SIL OFL 1.1 CJK fallback fonts (Google Noto CJK SC).
# These provide legally redistributable cross-platform rendering when an OFD
# document does not embed its fonts and the local OS does not have the exact
# declared font installed.
#
# Not committed to git (size). Run once after cloning.
set -euo pipefail

dest="$(cd "$(dirname "$0")/.." && pwd)/crates/ofd-core/assets/fonts"
base="https://raw.githubusercontent.com/notofonts/noto-cjk/main"
mkdir -p "$dest"

# Remove any legacy non-redistributable font files from older checkouts.
rm -f "$dest/SIMFANG.TTF" "$dest/simhei.ttf" "$dest/simkai.ttf" "$dest/simsun.ttf" "$dest/xbst.ttf"

for spec in \
  "NotoSerifSC-Regular.otf|Serif/SubsetOTF/SC/NotoSerifSC-Regular.otf|e8f396decc1f0963a016a989c3d8852e863d1350996f573860a80767c83a1cd3" \
  "NotoSerifSC-Bold.otf|Serif/SubsetOTF/SC/NotoSerifSC-Bold.otf|24693d48bdb9152f0a06b02af625638a1097abd6de4010ebba027f6e82710527" \
  "NotoSansSC-Regular.otf|Sans/SubsetOTF/SC/NotoSansSC-Regular.otf|faa6c9df652116dde789d351359f3d7e5d2285a2b2a1f04a2d7244df706d5ea9" \
  "NotoSansSC-Bold.otf|Sans/SubsetOTF/SC/NotoSansSC-Bold.otf|c6cb5a93abaa9edc8ee7463b7ebb7f42d618d40e6ed2f7a5371c97b0b64767c0" \
  "OFL-1.1.txt|Serif/LICENSE|6a73f9541c2de74158c0e7cf6b0a58ef774f5a780bf191f2d7ec9cc53efe2bf2"
do
  IFS='|' read -r name rel expected <<< "$spec"
  target="$dest/$name"
  if [[ -f "$target" ]]; then
    if command -v sha256sum >/dev/null 2>&1; then
      existing="$(sha256sum "$target" | awk '{print $1}')"
    else
      existing="$(shasum -a 256 "$target" | awk '{print $1}')"
    fi
    if [[ "$existing" == "$expected" ]]; then
      echo "verified $name (cached)"
      continue
    fi
  fi
  echo "fetching $name"
  tmp="$dest/.$name.tmp"
  curl --fail --location --silent --show-error --retry 3 --max-time 180 \
    --output "$tmp" "$base/$rel"
  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$tmp" | awk '{print $1}')"
  else
    actual="$(shasum -a 256 "$tmp" | awk '{print $1}')"
  fi
  if [[ "$actual" != "$expected" ]]; then
    rm -f "$tmp"
    echo "checksum mismatch for $name (got $actual, expected $expected)" >&2
    exit 1
  fi
  mv "$tmp" "$target"
done
echo "done -> $dest (SIL OFL 1.1)"
