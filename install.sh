#!/usr/bin/env bash
# Install cmac from the latest GitHub release.
#
#   curl -fsSL https://raw.githubusercontent.com/elmerjacobo97/cmac/main/install.sh | bash
#   curl -fsSL .../install.sh | bash -s -- --version v0.1.1 --prefix "$HOME/.local/bin" --with-skill
#
# Downloads a prebuilt binary, verifies its SHA-256 checksum and copies it to a bin
# folder. It never uses sudo on its own.
set -euo pipefail

REPO="elmerjacobo97/cmac"
VERSION="latest"
PREFIX=""
WITH_SKILL=0

say() { printf '  %s\n' "$*"; }
die() { printf '  error: %s\n' "$*" >&2; exit 1; }

usage() {
  cat <<'USAGE'
Install cmac.

Options:
  --version vX.Y.Z   Install a specific release (default: latest)
  --prefix DIR       Install into DIR (default: /usr/local/bin if writable, else ~/.local/bin)
  --with-skill       Also install the AI agent skill (~/.claude/skills/cmac)
  -h, --help         Show this help
USAGE
}

while [ $# -gt 0 ]; do
  case "$1" in
    --version) VERSION="${2:?--version needs a value}"; shift 2 ;;
    --prefix) PREFIX="${2:?--prefix needs a value}"; shift 2 ;;
    --with-skill) WITH_SKILL=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
done

[ "$(uname -s)" = "Darwin" ] || die "cmac only runs on macOS"
[ "$(id -u)" -ne 0 ] || die "do not run this installer as root; it installs for your user"
command -v curl >/dev/null || die "curl is required"
command -v shasum >/dev/null || die "shasum is required"

case "$(uname -m)" in
  arm64) TARGET="aarch64-apple-darwin" ;;
  x86_64) TARGET="x86_64-apple-darwin" ;;
  *) die "unsupported architecture: $(uname -m)" ;;
esac

if [ -z "$PREFIX" ]; then
  if [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; then PREFIX="/usr/local/bin"; else PREFIX="$HOME/.local/bin"; fi
fi

if command -v brew >/dev/null && brew list --formula cmac >/dev/null 2>&1; then
  say "note: cmac is also installed with Homebrew; update that one with \`brew upgrade cmac\`."
fi

if [ "$VERSION" = "latest" ]; then
  BASE="https://github.com/$REPO/releases/latest/download"
else
  case "$VERSION" in v*) ;; *) VERSION="v$VERSION" ;; esac
  BASE="https://github.com/$REPO/releases/download/$VERSION"
fi

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
ASSET="cmac-$TARGET.tar.gz"

say "Downloading $ASSET ($VERSION)"
curl -fsSL --retry 3 -o "$TMP/$ASSET" "$BASE/$ASSET" || die "download failed: $BASE/$ASSET"
curl -fsSL --retry 3 -o "$TMP/SHA256SUMS" "$BASE/SHA256SUMS" || die "download failed: $BASE/SHA256SUMS"

say "Verifying checksum"
( cd "$TMP" && grep " $ASSET\$" SHA256SUMS | shasum -a 256 -c - >/dev/null ) || die "checksum mismatch for $ASSET"

tar -xzf "$TMP/$ASSET" -C "$TMP"
mkdir -p "$PREFIX"
install -m 0755 "$TMP/cmac-$TARGET/cmac" "$PREFIX/cmac"
say "Installed $("$PREFIX/cmac" --version) to $PREFIX/cmac"

case ":$PATH:" in
  *":$PREFIX:"*) ;;
  *) say "add it to your PATH:  echo 'export PATH=\"$PREFIX:\$PATH\"' >> ~/.zshrc && source ~/.zshrc" ;;
esac

if [ "$WITH_SKILL" -eq 1 ]; then
  "$PREFIX/cmac" skill install
fi

say "Try:  cmac stats"
