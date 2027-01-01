---
title: "Use exact rationals, Syllabics default glyphs, and a standalone dozenal-core crate"
description: "Isolate base-12 math, text-number translation, and domain helpers in a pure-Rust crate using arbitrary-precision rationals and ᘔ/Ɛ defaults."
type: adr
category: architecture
tags:
  - dozenal
  - rust
  - architecture
  - mcp
status: accepted
created: 2027-01-01
updated: 2027-01-01
author: project owner
project: dozenal
related: []
---

# ADR-001: Use exact rationals, Syllabics default glyphs, and a standalone dozenal-core crate

## Status

Accepted

## Context

### Background and Problem Statement

Converting base-10 numbers, fractions, written English number words, and whole
text blobs into duodecimal (base 12) exposes two structural problems. First,
finite decimal fractions with a factor of 5 in their denominator (such as
`0.1` or `19.95`) become infinite repeating expansions in base 12, so IEEE 754
floating-point conversion corrupts trailing digits and hides exact cycles.
Second, transdecimal glyphs vary across communities (`ᘔ`/`Ɛ`, Pitman `↊`/`↋`,
`X`/`E`, `T`/`E`, `A`/`B`), and coupling core logic directly inside the Model
Context Protocol (MCP) server crate would block reuse as a standalone Rust
library and command-line tool.

## Decision Drivers

### Primary Decision Drivers

1. **Standalone Rust crate first.** WHEN another Rust library or command-line
   tool imports base-12 conversion, THE crate SHALL expose all conversion,
   lexical, blob, calculator, and unit APIs without requiring Tokio, HTTP, or
   MCP dependencies.
2. **Exact base-10 and base-12 arithmetic.** WHEN a user converts a finite
   decimal, duodecimal, or vulgar fraction, THE library SHALL compute the exact
   rational result and detect repeating cycles without floating-point drift.
3. **Syllabics default with multi-dialect support.** WHEN no dialect is
   specified, THE library SHALL emit `ᘔ` (`U+1614`) and `Ɛ` (`U+0190`) with
   the Humphrey point (`;`), while parsing all five standard dialects on input.

### Secondary Decision Drivers

1. **Template crate integrity.** Keep every `mcpref-*` template crate untouched
   so `scripts/check-template-crates.mjs` continues to pass.
2. **Zero unsafe code and minimal dependency surface.** Avoid adding external
   big-integer crates beyond the workspace's existing dependencies.

## Considered Options

### Option 1: Standalone `dozenal-core` crate with internal `BigUint`/`Rational` and `ᘔ`/`Ɛ` default (chosen)

**Description**: Place all duodecimal logic in `crates/dozenal-core` backed by
a small pure-Rust arbitrary-precision `BigUint` and reduced `Rational`, default
to `Dialect::Syllabics` (`ᘔ`/`Ɛ`), and depend on `dozenal-core` from
`crates/dozenal-custom`.

**Advantages**:

- Reusable as a standalone zero-`unsafe` Rust library crate with only `serde`,
  `schemars`, and `thiserror`.
- Lossless rational arithmetic with exact repetend detection and zero
  floating-point rounding noise.
- Keeps every `mcpref-*` template crate untouched and preserves feature-matrix
  checks.

**Disadvantages**:

- Maintains a small custom `BigUint` implementation (~350 lines) instead of
  delegating to an external big-integer crate.
- Default `ᘔ`/`Ɛ` differs from Unicode 8.0 Pitman (`↊`/`↋`), requiring users
  who want Pitman output to select `Dialect::Pitman`.

**Risk Assessment**:

- **Technical Risk**: Low. Exact binary long division and Euclidean GCD are
  covered by unit and integration tests above 95% line coverage.
- **Schedule Risk**: Low. Implemented and verified in the initial release.
- **Ecosystem Risk**: Low. All five dialects are accepted on input and
  selectable on output.

### Option 2: IEEE 754 `f64` conversion embedded directly in `crates/dozenal-custom`

**Description**: Implement conversions with standard `f64` arithmetic directly
inside the MCP tool handlers without a separate core crate.

**Advantages**:

- Smaller initial code footprint and fewer workspace crates.

**Disadvantages**:

- Binary floating-point rounding corrupts decimal fractions such as `0.1` and
  `19.95` and prevents exact cycle detection.
- Ties conversion code to `rmcp` and `tokio`, preventing standalone Rust crate
  adoption.

**Disqualifying Factor**: Fails both the standalone Rust crate requirement and
exact fractional conversion fidelity.

**Risk Assessment**:

- **Technical Risk**: High. Floating-point inaccuracies surface on common
  currency and decimal inputs.
- **Schedule Risk**: Low.
- **Ecosystem Risk**: High. No reusable Rust library surface exists.

## Decision

Implement all duodecimal conversion, English number-word translation, string
blob rewriting, exact base-12 arithmetic, metrology, carpentry, and music
pitch-class helpers in `crates/dozenal-core` using internal exact `BigUint` and
`Rational` types, with `Dialect::Syllabics` (`ᘔ`/`Ɛ`) and Humphrey point (`;`)
as defaults, and expose them to MCP clients through `crates/dozenal-custom`.

## Consequences

### Positive

1. Rust callers can depend on `dozenal-core` without pulling in async runtimes
   or MCP server crates.
2. Exact fractions such as `1/3` (`0;4`) and `19.95` (`17;Ɛ(4972)`) round-trip
   losslessly without floating-point errors.
3. All 23 template crates remain unmodified and verifiable.

### Negative

1. Custom `BigUint` division is bit-by-bit rather than Knuth multi-word
   division, so extremely large inputs must stay bounded by `MAX_EXPONENT`
   (`2048`) and `MAX_INPUT_LEN` (`512`).
2. `Dialect::Syllabics` uses non-ASCII characters (`ᘔ`, `Ɛ`), so ASCII-only
   consumers must explicitly select `dsa-ascii`, `forte`, or `hex`.

### Neutral

1. `crates/dozenal-core` is registered in `justfile` beside `dozenal` and
   `dozenal-custom` so `just check` and `just gate` verify it automatically.

## Decision Outcome

Met when `cargo test -p dozenal -p dozenal-core -p dozenal-custom --all-features`,
`cargo llvm-cov --fail-under-lines 90`, and `node scripts/check-template-crates.mjs`
all pass.

## Related Decisions

- None.

## Links

- [dozenal-core Crate and MCP Tool Reference](../reference/dozenal-api-and-tools.md)
- [Why Dozenal Uses Exact Rationals, Syllabics Defaults, and Guarded Blob Translation](../explanation/dozenal-design-and-exact-arithmetic.md)

## More Information

- **Date:** 2027-01-01
- **Source:** Owner decisions on 2027-01-01 (Rust project on `modelcontextprotocol-reference`, `ᘔ`/`Ɛ` preferred default, Rust crate as first surface, text-number and string-blob translation); internal `BigUint`/`Rational` design derived to meet zero-drift and dependency-hygiene constraints.

## Audit

### 2027-01-01

**Status:** Compliant

**Findings:**

| Finding | Files | Anchor | Assessment |
|---|---|---|---|
| Exact rational conversion and repetend detection verified | `crates/dozenal-core/src/convert.rs` | `detects_exact_terminating_and_repeating_fractions` | compliant |
| Default `ᘔ`/`Ɛ` dialect and multi-dialect decoding verified | `crates/dozenal-core/src/dialect.rs` | `default_dialect_is_syllabics` | compliant |
| MCP tool safety and schema validation verified | `crates/dozenal/tests/safety.rs` | `every_tool_is_safe` | compliant |
| Template crates remain unmodified | `scripts/check-template-crates.mjs` | `main` | compliant |

**Summary:** All core crate boundaries, exact arithmetic invariants, dialect defaults, and template integrity checks pass with 96.12% line coverage.

**Action Required:** None.
