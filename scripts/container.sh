#!/usr/bin/env bash
# Builds the image for x86-64 and ARM64, and runs each one with a read-only file system, no Linux
# capabilities, and no root user, and with no network unless it serves HTTP. Needs Docker, which has to run programs for both.
#
# usage: scripts/container.sh [FEATURES]      FEATURES is a list for Cargo, such as stdio,tools
# exit:  0 ok, 1 a check failed, 4 Docker is not running
set -euo pipefail
cd "$(dirname "$0")/.."

features="${1:-}"
image="local-check-$$"
doz_image="local-check-doz-$$"
name="local-check-$$"
work="$(mktemp -d)"
mkdir "$work/public"
helper=""
clean() {
    if [ -n "$helper" ]; then
        kill "$helper" 2>/dev/null || true
        wait "$helper" 2>/dev/null || true
    fi
    docker rm -f "$name" >/dev/null 2>&1 || true
    docker image rm -f "$image:amd64" "$image:arm64" "$doz_image:amd64" "$doz_image:arm64" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap clean EXIT

fail() {
    echo "container: $1" >&2
    exit 1
}
if ! docker info >/dev/null 2>&1; then
    echo "container: Docker is not running; start it and try again" >&2
    exit 4
fi
limits=(--read-only --cap-drop ALL --security-opt no-new-privileges)

build() {
    docker buildx build --quiet --load --platform "linux/$1" --target dozenal \
        --build-arg "FEATURES=$features" --tag "$image:$1" . >/dev/null
    docker buildx build --quiet --load --platform "linux/$1" --target doz \
        --build-arg PACKAGE=dozenal-cli --build-arg BIN=doz --tag "$doz_image:$1" . >/dev/null
}
build amd64 &
other=$!
build arm64 || fail "arm64: the build failed"
wait "$other" || fail "amd64: the build failed"

# The files of an exported image, without the empty places that Docker itself adds.
files_of() {
    docker create --name "$name" "$@" >/dev/null
    docker export "$name" | tar -tf - | grep -vE '^(\.dockerenv|dev/.*|proc/|sys/|etc/.*)$|/$' | sort >"$work/files" || true
}

meta='"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"check","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}}'
discover="$(printf '{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{%s}}' "$meta")"
# What the program offers when it runs over standard input and output, with nothing else.
ask_first() {
    docker run --rm --interactive --platform "linux/$1" "${limits[@]}" --network none "$image:$1" stdio <<<"$discover" 2>"$work/log"
}

for arch in amd64 arm64; do
    run=(docker run --rm --interactive --platform "linux/$arch" "${limits[@]}" --network none "$image:$arch")

    # The image holds the program and nothing else.
    files_of --platform "linux/$arch" "$image:$arch"
    docker cp -q "$name:/server" "$work/server"
    docker rm "$name" >/dev/null
    [ "$(cat "$work/files")" = server ] || fail "$arch: the image holds more than the program: $(cat "$work/files")"
    case "$arch" in amd64) machine="3e 00" ;; *) machine="b7 00" ;; esac
    [ "$(od -An -tx1 -j18 -N2 "$work/server" | xargs)" = "$machine" ] || fail "$arch: built for another processor"
    [ "$(docker image inspect --format '{{.Config.User}}' "$image:$arch")" = 65532:65532 ] || fail "$arch: runs as another user"

    # `scratch` has no loader and no libraries, so a program that starts is static.
    "${run[@]}" --help >"$work/help" || fail "$arch: the program does not start"
    has() { grep -qE "^  $1( |$)" "$work/help"; }
    expect() {
        case "$1" in *'"supportedVersions":["2026-07-28"]'*) ;; *) fail "$arch: unexpected answer: $1" ;; esac
    }
    if has stdio; then
        answer="$(ask_first "$arch")" || fail "$arch: the program failed: $(cat "$work/log")"
        expect "$answer"
    fi

    started() {
        for _ in $(seq 1 50); do
            docker logs "$name" 2>&1 | grep -q "$1" && return
            sleep 0.1
        done
        fail "$arch: it did not start: $(docker logs "$name" 2>&1)"
    }
    # As process 1, it has to stop by itself when the platform asks.
    stops() {
        docker stop --time 10 "$name" >/dev/null
        code="$(docker inspect --format '{{.State.ExitCode}}' "$name")"
        docker rm "$name" >/dev/null
        [ "$code" = 0 ] || fail "$arch: it did not stop when asked, and ended with $code"
    }
    if has stdio; then
        docker run --detach --interactive --name "$name" --platform "linux/$arch" "${limits[@]}" --network none "$image:$arch" stdio >/dev/null
        started server_started
        stops
    fi
    # Starts it on the network, with these options, and finds where it can be reached.
    serve() {
        options=(http --listen 0.0.0.0:8080 "$@")
        docker run --detach --name "$name" --platform "linux/$arch" "${limits[@]}" --network bridge \
            --add-host host.docker.internal:host-gateway --volume "$work/public:/public:ro" \
            --publish 127.0.0.1::8080 "$image:$arch" "${options[@]}" >/dev/null
        started http_listening
        at="http://$(docker port "$name" 8080/tcp | head -1)"
        curl --silent --fail --max-time 10 "$at/readyz" || fail "$arch: it is not ready"
    }
    ask() {
        curl --silent --max-time 20 "$at/mcp" --data "$discover" --header 'Content-Type: application/json' \
            --header 'Accept: application/json, text/event-stream' --header 'MCP-Protocol-Version: 2026-07-28' \
            --header 'Mcp-Method: server/discover' "$@"
    }
    if has http; then
        serve --public-url http://localhost:8080/mcp --allow-no-authorization --allow-plain-http
        answer="$(ask --fail)" || fail "$arch: no answer over HTTP"
        expect "$answer"
        stops
        echo "ok: $arch answers over HTTP"
    fi

    size="$(wc -c <"$work/server" | xargs)"
    echo "ok: dozenal $arch, $((size / 1024)) KiB"

    # Verify the `doz` CLI scratch image for the same architecture.
    files_of --platform "linux/$arch" "$doz_image:$arch"
    docker cp -q "$name:/doz" "$work/doz"
    docker rm "$name" >/dev/null
    [ "$(cat "$work/files")" = doz ] || fail "doz $arch: the image holds more than the program: $(cat "$work/files")"
    [ "$(od -An -tx1 -j18 -N2 "$work/doz" | xargs)" = "$machine" ] || fail "doz $arch: built for another processor"
    [ "$(docker image inspect --format '{{.Config.User}}' "$doz_image:$arch")" = 65532:65532 ] || fail "doz $arch: runs as another user"
    doz_run=(docker run --rm --interactive --platform "linux/$arch" "${limits[@]}" --network none "$doz_image:$arch")
    "${doz_run[@]}" --version >/dev/null || fail "doz $arch: --version failed"
    doz_out="$("${doz_run[@]}" <<< "35")" || fail "doz $arch: conversion failed"
    [ "$doz_out" = "2Ɛ" ] || fail "doz $arch: unexpected output: $doz_out"
    doz_size="$(wc -c <"$work/doz" | xargs)"
    echo "ok: doz $arch, $((doz_size / 1024)) KiB"
done
