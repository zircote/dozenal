---
title: "Prune unused template crates and detach from template.toml synchronization"
description: "Remove 17 unused mcpref-* crates, 21 unused dependencies, sample content, and template-sync lock scripts to leave a lean 9-crate stdio/http/tools workspace."
type: adr
category: architecture
tags:
  - dozenal
  - rust
  - architecture
  - dependencies
status: accepted
created: 2027-01-01
updated: 2027-01-02
author: project owner
project: dozenal
related:
  - ADR-001-dozenal-core-and-dialect.md
---

# ADR-002: Prune unused template crates and detach from template.toml synchronization

## Status

Accepted

## Context

### Background and Problem Statement

Generating this repository from `modelcontextprotocol-reference` via
`cargo-generate` installed 23 `mcpref-*` workspace crates, 39 external
workspace dependencies, generic template files under `content/`, and a
`template.toml` SHA-256 integrity gate (`scripts/check-template-crates.mjs`)
designed to keep every template crate unmodified for wholesale template
updates.

In practice, `dozenal` only exposes five Model Context Protocol (MCP) tools
over `stdio` and `http`. Seventeen of the 23 `mcpref-*` crates (more than
21,300 lines of Rust plus binary cosign test fixtures), 38 feature modules and
integration tests inside `crates/mcpref-server`, and 21 external dependencies
(including `aws-lc-rs`, `rustls`, `opentelemetry*`, `jsonwebtoken`, `rcgen`,
`tar`, `flate2`, and `ureq`) were never used by the `dozenal` server. Keeping
that dead code inflated the repository, widened the Dependabot and
supply-chain footprint, and forced the repository to maintain documentation
for features `dozenal` does not ship.

## Decision Drivers

### Primary Decision Drivers

1. **Eliminate unused template code and dependencies.** WHEN `cargo metadata`
   or `just gate` runs on the workspace, THE workspace SHALL contain only
   crates and external dependencies exercised by `dozenal` (`stdio`, `http`,
   and `tools`).
2. **Preserve MCP 2026-07-28 runtime safety.** WHEN `dozenal` runs over
   `stdio` or `http`, THE server SHALL retain the protocol framing, host and
   origin guards, concurrency and timeout limits, and `mcpref-testkit` safety
   checks from `mcpref-core`, `mcpref-tools`, `mcpref-stdio`, `mcpref-http`,
   and `mcpref-server`.

### Secondary Decision Drivers

1. **Simplify maintenance and CI.** Use `--workspace` in `justfile` so every
   crate in the repository is formatted, linted, tested, and measured for
   coverage.
2. **Document detachment explicitly.** Amend the secondary template-crate
   integrity driver in `ADR-001` without altering `ADR-001`'s accepted core
   architecture decisions.

## Considered Options

### Option 1: Prune all 17 unused `mcpref-*` crates and template-sync machinery (chosen)

**Description**: Remove the 17 unused `mcpref-*` crates (`apps`, `auth`,
`completion`, `content`, `content-oci`, `events`, `events-webhook`, `example`,
`https`, `input`, `prompts`, `resources`, `server-card`, `skills`,
`subscriptions`, `tasks`, `telemetry`), trim `mcpref-server` to `stdio`,
`http`, and `tools`, drop 21 unused workspace dependencies, remove template
sample `content/` and `content.Dockerfile`, and remove `template.toml` and
`scripts/check-template-crates.mjs` / `scripts/update-template.mjs`.

**Advantages**:

- Removes over 27,000 lines of unused Rust code, binary fixtures, and 21
  external dependencies from `Cargo.toml` and `Cargo.lock`.
- Retains the proven `mcpref-core`, `mcpref-tools`, `mcpref-stdio`,
  `mcpref-http`, `mcpref-server`, and `mcpref-testkit` safety foundation.
- Lets `justfile` run `--workspace` so zero dead crates remain in the repo.

**Disadvantages**:

- Detaches from automated `scripts/update-template.mjs` crate replacement;
  future upstream fixes to `mcpref-*` must be ported manually.
- Drops `resources` and `prompts` support until explicitly re-added if needed.

**Risk Assessment**:

- **Technical Risk**: Low. Every remaining crate compiles, passes `just gate`
  (including `features --ends`, clippy, coverage, and `cargo deny`), and keeps
  the exact same five MCP tools.
- **Schedule Risk**: Low. Contained to one cleanup pull request.
- **Ecosystem Risk**: Low. No public `dozenal-core` API or MCP tool schema
  changes.

### Option 2: Keep all 23 `mcpref-*` crates unmodified to preserve `template.toml` sync

**Description**: Leave every unused `mcpref-*` crate, fixture, and workspace
dependency in the repository so `scripts/check-template-crates.mjs` and
`scripts/update-template.mjs` remain functional.

**Advantages**:

- Automated wholesale replacement of `mcpref-*` crates if upstream releases a
  new template version.

**Disadvantages**:

- Retains ~27,000 lines of dead template code, 21 unused external crates, and
  irrelevant security-advisory / Dependabot churn for features `dozenal` never
  enables.

**Disqualifying Factor**: Fails the primary driver to eliminate dead template
code and unused dependencies.

**Risk Assessment**:

- **Technical Risk**: Medium. Dead crates and dependencies create ongoing
  maintenance and Dependabot noise.
- **Schedule Risk**: Low.
- **Ecosystem Risk**: Low.

### Option 3: Remove `mcpref-*` entirely and wire `dozenal` directly onto `rmcp`

**Description**: Delete all 23 `mcpref-*` crates and write a custom `rmcp`
server harness directly inside `crates/dozenal`.

**Advantages**:

- Smallest possible crate count (three crates).

**Disadvantages**:

- Discards tested `mcpref-http` host/origin/HTTPS guards, `mcpref-tools`
  per-call timeout and concurrency isolation, RFC 9457 error formatting, and
  `mcpref-testkit` safety verification.

**Disqualifying Factor**: Re-implements safety-critical transport and tool
isolation already proven in the remaining six `mcpref-*` crates.

**Risk Assessment**:

- **Technical Risk**: High. Rewriting transport and tool guards risks
  introducing security regressions.
- **Schedule Risk**: Medium.
- **Ecosystem Risk**: Low.

## Decision

Prune the workspace to nine crates (`dozenal-core`, `dozenal-custom`,
`dozenal`, `mcpref-core`, `mcpref-tools`, `mcpref-stdio`, `mcpref-http`,
`mcpref-server`, and `mcpref-testkit`), trim `mcpref-server` and `dozenal`
features to `stdio`, `http`, and `tools`, remove 21 unused external workspace
dependencies, delete sample `content/`, `content.Dockerfile`, `template.toml`,
and the template-sync scripts/docs, and switch `justfile` recipes to
`--workspace`. This amends the secondary template-crate integrity driver in
`ADR-001` while keeping `ADR-001`'s accepted `dozenal-core`, exact-rational,
and Syllabics dialect decisions intact.

## Consequences

### Positive

1. Workspace shrinks from 26 crates to 9 crates and from 39 external
   dependencies to 18.
2. Every crate in the repository is built, linted, tested, and measured for
   coverage by `just gate`.
3. `Dockerfile` no longer needs conditional `clang` / `musl-dev` packages for
   `aws-lc-sys`.

### Negative

1. Upstream `modelcontextprotocol-reference` template updates can no longer be
   applied automatically via `scripts/update-template.mjs`.
2. Adding `resources` or `prompts` later requires reintroducing those
   providers intentionally.

### Neutral

1. The six kept runtime crates keep their `mcpref-*` names to preserve clear
   attribution to `modelcontextprotocol-reference`.

## Decision Outcome

Met when `just gate`, `just features`, and `cargo deny check` pass on the
nine-crate workspace with zero unused workspace members or dependencies.

## Related Decisions

- [ADR-001](ADR-001-dozenal-core-and-dialect.md): Amends the secondary
  template-crate integrity driver while retaining all primary `dozenal-core`,
  exact-arithmetic, and Syllabics dialect decisions.

## Links

- [`dozenal-core` Crate and MCP Tool Reference](../reference/dozenal-api-and-tools.md)
- [Errors reference](../reference/errors.md)

## More Information

- **Date:** 2027-01-01
- **Source:** Project owner decision on 2027-01-01 to prune all 17 unused
  template crates, sample `content/`, `content.Dockerfile`, and template-sync
  scripts, keeping `stdio`, `http`, and `tools`.

## Audit

### 2027-01-02

**Status:** Compliant

**Findings:**

| Finding | Files | Anchor | Assessment |
|---|---|---|---|
| Unused template crates, dependencies, and sync scripts removed (workspace later added `dozenal-cli` as a 10th crate in `v0.1.1`) | `Cargo.toml` | `[workspace]` | compliant |
| `just gate` and `just features --ends` pass locally and on GitHub Actions | `.github/workflows/ci.yml` | `gate` | compliant |

**Summary:** Unused template crates, dependencies, and sync scripts are removed; full `just gate`, `just features --ends`, and MCP 2026-07-28 conformance pass locally and in CI.

**Action Required:** None.
