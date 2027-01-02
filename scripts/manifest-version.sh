#!/usr/bin/env bash
# Print the workspace version declared in Cargo.toml.
#
# usage: scripts/manifest-version.sh
# exit:  0 ok, 4 no manifest, or no version in it
set -euo pipefail

cd "$(dirname "$0")/.."

toml_version() {
    awk -v tables="$2" '
        /^\[/ { table = $0; sub(/[[:space:]]*(#.*)?$/, "", table); next }
        index(tables, table " ") && /^version[[:space:]]*=[[:space:]]*"/ {
            split($0, part, "\""); print part[2]; exit
        }
    ' "$1"
}

version=""
if [ -f Cargo.toml ]; then
    version="$(toml_version Cargo.toml '[workspace.package] [package] ')"
fi

if [ -z "$version" ]; then
    echo "manifest-version: no version in Cargo.toml" >&2
    exit 4
fi
printf '%s\n' "$version"
