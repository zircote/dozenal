# The program alone, in an image with nothing else: no shell, no libraries, no package manager.
#
# FEATURES is the list for Cargo, such as "stdio,tools". Empty means the default ones.

FROM --platform=$BUILDPLATFORM rust:1.100.1-alpine@sha256:1906bb6dd3d6de828a5b0707f06fb35c1f1de4e79c3bceb0193df54e7caa6d32 AS build
ARG TARGETARCH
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
    # HTTPS and the signature of a mount need a library in C. Building it takes a C compiler, and the headers
    # of the C library.
    if cargo tree --locked --target "$target" --prefix none -p dozenal "$@" | grep -q '^aws-lc-sys '; then \
        cpu="${target%%-*}"; \
        apk add --no-cache clang; \
        apk add --root /headers --arch "$cpu" --initdb --no-cache --no-scripts \
            --keys-dir /usr/share/apk/keys --repositories-file /etc/apk/repositories musl-dev; \
        export CC="clang --target=$cpu-alpine-linux-musl --sysroot=/headers"; \
    fi; \
    cargo build --release --locked --target "$target" -p dozenal "$@"; \
    cp "target/$target/release/dozenal" /server

FROM scratch
COPY --from=build /server /server
# A number, because the image has no list of users. Nothing in the image belongs to this one.
USER 65532:65532
ENTRYPOINT ["/server"]
CMD ["stdio"]
