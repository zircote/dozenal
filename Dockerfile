# Minimal scratch images for the workspace binaries (`dozenal` MCP server and `doz` CLI):
# no shell, no dynamic libraries, no package manager.
#
# Build examples:
#   docker build --tag dozenal .
#   docker build --target doz --build-arg PACKAGE=dozenal-cli --build-arg BIN=doz --tag doz .

FROM --platform=$BUILDPLATFORM rust:1.101.0-alpine@sha256:8d4d01b8a90fa378730b35ca7a07c6dae02c95a3b4ca5e4905807206f26ae997 AS build
ARG TARGETARCH
ARG PACKAGE=dozenal
ARG BIN=dozenal
ARG FEATURES=""
WORKDIR /src
COPY . .
# Rust's own linker and C library, so that one computer can build for both processors.
ENV RUSTFLAGS="-C linker=rust-lld -C link-self-contained=yes -C target-feature=+crt-static"
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=target-$TARGETARCH \
    set -eu; \
    case "$TARGETARCH" in \
        amd64) target=x86_64-unknown-linux-musl ;; \
        arm64) target=aarch64-unknown-linux-musl ;; \
        *) echo "no build for $TARGETARCH; use amd64 or arm64" >&2; exit 1 ;; \
    esac; \
    rustup target add "$target"; \
    if [ -n "$FEATURES" ]; then set -- --no-default-features --features "$FEATURES"; else set --; fi; \
    cargo build --release --locked --target "$target" -p "$PACKAGE" --bin "$BIN" "$@"; \
    cp "target/$target/release/$BIN" /bin-out

FROM scratch AS doz
COPY --from=build /bin-out /doz
USER 65532:65532
ENTRYPOINT ["/doz"]

# Default final stage builds the `dozenal` MCP server binary.
FROM scratch AS dozenal
COPY --from=build /bin-out /server
USER 65532:65532
ENTRYPOINT ["/server"]
CMD ["stdio"]
