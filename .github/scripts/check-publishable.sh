#!/usr/bin/env bash
# Checks that every publishable crate in the workspace can be published as it is, before a release
# makes anything public. Fails (or warns with --report) when a publishable crate:
#
#   - depends on a workspace crate with `publish = false`, also optionally, or
#   - is not yet on crates.io (Trusted Publishing cannot publish a crate for the first time).
#
# Usage: .github/scripts/check-publishable.sh [--report]
#   --report  print findings as warnings and exit 0 (for dry-run rehearsals)
set -euo pipefail

index="${CRATES_INDEX:-https://index.crates.io}"
level=error
case "${1:-}" in
"") ;;
--report) level=warning ;;
*)
    echo "usage: $0 [--report]" >&2
    exit 2
    ;;
esac

if [ -n "${CARGO_METADATA:-}" ]; then
    metadata=$(<"$CARGO_METADATA")
else
    metadata=$(cargo metadata --no-deps --locked --format-version 1)
fi

problems=0
problem() {
    problems=$((problems + 1))
    echo "::${level}::$1"
}

# Sparse index path: https://doc.rust-lang.org/cargo/reference/registry-index.html
place() {
    local name="$1"
    case "${#name}" in
    1 | 2) echo "${#name}/${name}" ;;
    3) echo "3/${name:0:1}/${name}" ;;
    *) echo "${name:0:2}/${name:2:2}/${name}" ;;
    esac
}

blocked=$(jq -r '
    [.packages[] | select(.publish == []) | .name] as $kept
    | .packages[] | select(.publish != []) | .name as $crate
    | [.dependencies[]
        | select(.path != null and (.kind != "dev" or .req != "*"))
        | .name | select(IN($kept[]))]
    | unique[] | "\($crate) \(.)"' <<<"$metadata")
while read -r crate dependency; do
    [ -n "$crate" ] || continue
    problem "${crate} depends on ${dependency}, which has publish = false: crates.io refuses ${crate}"
done <<<"$blocked"

names=$(jq -r '.packages[] | select(.publish != []) | .name' <<<"$metadata")
if [ -z "$names" ]; then
    problem "no crate of the workspace is publishable"
fi
for name in $names; do
    code=$(curl --silent --show-error --output /dev/null --write-out '%{http_code}' \
        --user-agent release-check --max-time 30 --retry "${CRATES_RETRIES:-4}" \
        --retry-connrefused "${index}/$(place "$name")") || code="no answer"
    case "$code" in
    200) ;;
    404) problem "${name} is not on crates.io, and Trusted Publishing cannot publish a crate for the first time" ;;
    *) problem "cannot tell if ${name} is on crates.io (${code}): check https://status.crates.io and retry" ;;
    esac
done

if [ "$problems" -eq 0 ]; then
    echo "every crate to publish can be published"
    exit 0
fi
echo "${problems} problem(s). See docs/runbooks/release.md"
[ "$level" = warning ]
