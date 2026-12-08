#!/usr/bin/env bash
set -euo pipefail

assets="$(cd "$(dirname "${BASH_SOURCE[0]}")/../ui/assets" && pwd)"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
svg="$scratch/favicon.svg"

# Set the SVG's intrinsic size before rasterizing so the 180px image
# is rendered from vectors at its final size.
for size in 32 180; do
    name=favicon-32
    if [[ "$size" == 180 ]]; then
        name=apple-touch-icon
    fi
    sed "1s/width=\"32\" height=\"32\"/width=\"$size\" height=\"$size\"/" "$assets/favicon.svg" > "$svg"
    sips -s format png "$svg" --out "$assets/$name.png" >/dev/null
done
