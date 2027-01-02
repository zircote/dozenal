# Task runner. Three levels of checks, each one longer than the one before, and each holds the one before it:
# `just check`, `just gate`, `just release`.
set shell := ["bash", "-euo", "pipefail", "-c"]

# A `just` that a recipe starts prints the time of each recipe that it runs
export JUST_TIME := "true"

# List recipes
default:
    @just --list

# The format, the lints, the tests, and the form of the pages and the scripts. Groups that do not share a build
# folder run at the same time.
[parallel]
check: fmt-check rust-checks scripts-lint docs-lint

# These share a build folder, so they take turns
[private]
rust-checks: lint test

# `check` without the standalone `test` step because `coverage` runs every workspace test.
[private]
[parallel]
gate-checks: fmt-check lint scripts-lint docs-lint

# `check` (with tests run once under `coverage`), and the checks that take minutes. Each step prints its time
gate:
    just gate-checks coverage doc-test msrv deny doc-build
    just features --ends

# `gate`, and the checks that take longest
release: gate
    just features
    just conformance
    just container

# End-to-end MCP 2026-07-28 conformance suite (Rust stdio/http + official @modelcontextprotocol/conformance)
conformance:
    cargo build -p dozenal --locked
    cargo test -p dozenal --test conformance --all-features --locked
    node scripts/conformance.mjs --bin target/debug/dozenal

# Build and test with no feature, each one, and all of them. `--ends` takes only the first and the last
features *OPTIONS:
    node scripts/features.mjs {{OPTIONS}}

# Add a working sample, with a test: `just new tool NAME` or `just new feature NAME`
new KIND NAME:
    node scripts/new.mjs {{quote(KIND)}} {{quote(NAME)}}

# Build the image for both processors, and run it with nothing but the program: `just container stdio,tools`
container FEATURES="":
    scripts/container.sh {{quote(FEATURES)}}

# Runs every test. The examples in the documentation take long to build, so `gate` runs them, as `doc-test`
test:
    cargo test --workspace --all-features --lib --bins --tests

# Run one test by name
test-single NAME:
    cargo test --workspace --all-features {{NAME}}

# Runs every test, and fails under 90% line coverage. Needs cargo-llvm-cov
coverage:
    cargo llvm-cov --workspace --all-features --fail-under-lines 90

# Only the examples in the documentation. `test` and `coverage` leave them out
doc-test:
    cargo test --workspace --all-features --doc

fmt:
    cargo fmt --all

fmt-check:
    cargo fmt --all -- --check

lint:
    cargo clippy --workspace --all-targets --all-features -- -D warnings

doc-build:
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features

deny:
    cargo deny check

# Build on the minimum supported Rust version
msrv:
    cargo +1.95 check --workspace --all-features --target-dir "$(scripts/build-folder.sh)/msrv"

# Workflows, action pins, and shell scripts
scripts-lint:
    actionlint
    scripts/check-pins.sh
    git ls-files -z --cached --others --exclude-standard '*.sh' | xargs -0 shellcheck

# The form of every Markdown page
docs-lint:
    npx --yes markdownlint-cli2@0.25.0 '**/*.md' '#target' '#node_modules'
