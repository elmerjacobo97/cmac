#!/usr/bin/env bash
# Renders the Homebrew formula for a published release.
#   scripts/update-formula.sh 0.1.0 [OUT]   (OUT defaults to dist/Formula/cmac.rb)
set -euo pipefail

VERSION="${1:?usage: $0 <version> [out]}"
VERSION="${VERSION#v}"
OUT="${2:-dist/Formula/cmac.rb}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SUMS="$(curl -fsSL "https://github.com/elmerjacobo97/cmac/releases/download/v$VERSION/SHA256SUMS")"

sha_for() { printf '%s\n' "$SUMS" | awk -v f="cmac-$1.tar.gz" '$2 == f { print $1 }'; }
ARM="$(sha_for aarch64-apple-darwin)"
INTEL="$(sha_for x86_64-apple-darwin)"
[ -n "$ARM" ] && [ -n "$INTEL" ] || { echo "missing checksums in SHA256SUMS for v$VERSION" >&2; exit 1; }

mkdir -p "$(dirname "$OUT")"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@SHA_ARM@/$ARM/" -e "s/@SHA_INTEL@/$INTEL/" \
  "$ROOT/packaging/homebrew/cmac.rb.tmpl" > "$OUT"
echo "wrote $OUT"
