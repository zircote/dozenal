#!/usr/bin/env bash
# Prints the folder that Cargo builds in. Cargo's own settings may name one, so it is not always `target` here.
#
# usage: scripts/build-folder.sh
# exit:  0 ok, or what Cargo gave
set -euo pipefail
cd "$(dirname "$0")/.."

cargo metadata --format-version 1 --no-deps |
    node -e 'process.stdout.write(JSON.parse(require("node:fs").readFileSync(0, "utf8")).target_directory + "\n")'
