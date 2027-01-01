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

# `check`, and the checks that take minutes. Each step prints its time
gate:
    just check coverage doc-test msrv deny doc-build
    just features --ends

# `gate`, and the checks that take longest
release: gate
    just features
    just container

# Build and test with no feature, each one, and all of them. `--ends` takes only the first and the last
features *OPTIONS:
    node scripts/features.mjs {{OPTIONS}}

# Add a working sample, with a test: `just new tool NAME`, `just new event NAME`, or `just new feature NAME`
new KIND NAME:
    node scripts/new.mjs {{quote(KIND)}} {{quote(NAME)}}

# Build the image for both processors, and run it with nothing but the program: `just container stdio,tools`
container FEATURES="":
    scripts/container.sh {{quote(FEATURES)}}

# In a project, each line below names its crates with `-p`. `just new feature` adds its crate to them. Add a
# crate that you make by hand to each line too, or no check builds it, and its tests never run.

# Runs every test. The examples in the documentation take long to build, so `gate` runs them, as `doc-test`
test:
    cargo test -p dozenal -p dozenal-core -p dozenal-custom -p mcpref-content -p mcpref-core -p mcpref-http -p mcpref-prompts -p mcpref-resources -p mcpref-stdio -p mcpref-testkit -p mcpref-tools --all-features --lib --bins --tests

# Run one test by name
test-single NAME:
    cargo test -p dozenal -p dozenal-core -p dozenal-custom -p mcpref-content -p mcpref-core -p mcpref-http -p mcpref-prompts -p mcpref-resources -p mcpref-stdio -p mcpref-testkit -p mcpref-tools --all-features {{NAME}}

# Runs every test, and fails under 90% line coverage. Needs cargo-llvm-cov
coverage:
    cargo llvm-cov -p dozenal -p dozenal-core -p dozenal-custom -p mcpref-content -p mcpref-core -p mcpref-http -p mcpref-prompts -p mcpref-resources -p mcpref-stdio -p mcpref-testkit -p mcpref-tools --all-features --fail-under-lines 90

# Only the examples in the documentation. `test` and `coverage` leave them out
doc-test:
    cargo test -p dozenal -p dozenal-core -p dozenal-custom -p mcpref-content -p mcpref-core -p mcpref-http -p mcpref-prompts -p mcpref-resources -p mcpref-stdio -p mcpref-testkit -p mcpref-tools --all-features --doc

fmt:
    cargo fmt -p dozenal -p dozenal-core -p dozenal-custom

fmt-check:
    cargo fmt -p dozenal -p dozenal-core -p dozenal-custom -- --check

lint:
    cargo clippy -p dozenal -p dozenal-core -p dozenal-custom -p mcpref-content -p mcpref-core -p mcpref-http -p mcpref-prompts -p mcpref-resources -p mcpref-stdio -p mcpref-testkit -p mcpref-tools --all-targets --all-features -- -D warnings

doc-build:
    RUSTDOCFLAGS="-D warnings" cargo doc -p dozenal -p dozenal-core -p dozenal-custom -p mcpref-content -p mcpref-core -p mcpref-http -p mcpref-prompts -p mcpref-resources -p mcpref-stdio -p mcpref-testkit -p mcpref-tools --no-deps --all-features

deny:
    cargo deny check

# Build on the minimum supported Rust version
msrv:
    cargo +1.95 check -p dozenal -p dozenal-core -p dozenal-custom -p mcpref-content -p mcpref-core -p mcpref-http -p mcpref-prompts -p mcpref-resources -p mcpref-stdio -p mcpref-testkit -p mcpref-tools --all-features --target-dir "$(scripts/build-folder.sh)/msrv"

# Workflows, action pins, and shell scripts
scripts-lint:
    actionlint
    scripts/check-pins.sh
    git ls-files -z --cached --others --exclude-standard '*.sh' | xargs -0 shellcheck

# The form of every Markdown page, and the crates of the template
docs-lint:
    npx --yes markdownlint-cli2@0.25.0 '**/*.md' '#target' '#node_modules'
    # Each crate of the template is as the record says. The template itself has no record
    node scripts/check-template-crates.mjs
