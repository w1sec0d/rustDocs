#!/usr/bin/env bash
# Build a clean source archive: every file git would track, nothing .gitignore excludes.
# Works without any commits. Usage: scripts/zip.sh [output.zip]   (default: rustdocs.zip)
#
# The archive also carries a standalone pnpm (Node bundled in) at tools/pnpm/pnpm, so a
# minimal Linux machine without Node or pnpm can run e.g. `tools/pnpm/pnpm -C web install`.
# The binary needs the tools/pnpm/dist/ folder next to it. The download is cached in
# target/pnpm-standalone/ and checked against a pinned SHA-256.
#   PNPM_VERSION, PNPM_PLATFORM (e.g. linux-arm64, linux-x64-musl), PNPM_SHA256: override the pin.
#   NO_PNPM=1: skip bundling pnpm.
set -euo pipefail
cd "$(dirname "$0")/.."

out="${1:-rustdocs.zip}"
case "$out" in /*) ;; *) out="$PWD/$out" ;; esac
rm -f "$out"

git ls-files --cached --others --exclude-standard -z \
  | grep -zv -x -F "$(basename "$out")" \
  | xargs -0 zip -q -X "$out"

if [ "${NO_PNPM:-}" != 1 ]; then
  version="${PNPM_VERSION:-12.16.1}"
  platform="${PNPM_PLATFORM:-linux-x64}"
  if [ "$version" = 12.16.1 ] && [ "$platform" = linux-x64 ]; then
    sha="${PNPM_SHA256:-565ff81174a14f6f7bd5d84c1b17e51031a80230d370a1fe24be5d16bd02a825}"
  else
    sha="${PNPM_SHA256:?set PNPM_SHA256 for pnpm $version $platform (see the release page on GitHub)}"
  fi

  cache="$PWD/target/pnpm-standalone"
  tarball="$cache/pnpm-$version-$platform.tar.gz"
  mkdir -p "$cache"
  if [ ! -f "$tarball" ]; then
    curl -fsSL -o "$tarball.part" \
      "https://github.com/pnpm/pnpm/releases/download/v$version/pnpm-$platform.tar.gz"
    mv "$tarball.part" "$tarball"
  fi
  if ! echo "$sha  $tarball" | sha256sum -c --quiet -; then
    rm -f "$tarball"
    echo "pnpm download failed its checksum; removed it" >&2
    exit 1
  fi

  stage="$(mktemp -d)"
  trap 'rm -rf "$stage"' EXIT
  mkdir -p "$stage/tools/pnpm"
  tar xzf "$tarball" -C "$stage/tools/pnpm"
  (cd "$stage" && zip -q -r -X "$out" tools)
fi

echo "Wrote $out ($(unzip -Z1 "$out" | wc -l) files, $(du -h "$out" | cut -f1))"
