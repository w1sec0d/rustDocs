#!/usr/bin/env bash
# Build a clean source archive: every file git would track, nothing .gitignore excludes.
# Works without any commits. Usage: scripts/zip.sh [output.zip]   (default: rustdocs.zip)
set -euo pipefail
cd "$(dirname "$0")/.."

out="${1:-rustdocs.zip}"
case "$out" in /*) ;; *) out="$PWD/$out" ;; esac
rm -f "$out"

git ls-files --cached --others --exclude-standard -z \
  | grep -zv -x -F "$(basename "$out")" \
  | xargs -0 zip -q -X "$out"

echo "Wrote $out ($(unzip -Z1 "$out" | wc -l) files, $(du -h "$out" | cut -f1))"
