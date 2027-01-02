---
id: 8e5994eb-ab9b-4b32-8f9a-3037e4cc4694
type: semantic
created: '2027-01-01T18:00:07-05:00'
diataxis_type: reference
title: Documentation index
description: Where to find each page about dozenal.
---

# Documentation

## Tutorials

- [Convert your first numbers and text to duodecimal](tutorials/first-dozenal-conversion.md): hands-on walkthrough of `dozenal-core` and the `doz` CLI

## How to

- [Convert numbers and text blobs with `dozenal-core`](how-to/use-dozenal-core-in-rust.md): use the Rust crate for exact conversion, number words, and blob rewriting
- [Connect the Dozenal Model Context Protocol (MCP) server to an AI client](how-to/connect-dozenal-mcp.md): register `dozenal` over `stdio` in Antigravity, Claude Code, and Claude Desktop

## Explanation

- [Why Dozenal uses exact rationals, Syllabics defaults, and guarded blob translation](explanation/dozenal-design-and-exact-arithmetic.md): design rationale behind base-12 exactness, glyph dialects, and prose parsing

## Reference

- [`dozenal-core` crate and MCP tool reference](reference/dozenal-api-and-tools.md): dialects, lexical styles, options, units, CLI flags, and all five MCP tool schemas
- [Errors](reference/errors.md): RFC 9457 startup and transport error types emitted by `dozenal`

## Runbooks

- [Release dozenal](runbooks/release.md): prepare, rehearse, tag, publish, and verify an attested release

## Decisions

| Record | Status | Summary |
| --- | --- | --- |
| [ADR-001](adr/ADR-001-dozenal-core-and-dialect.md) | Accepted | Use exact rationals, Syllabics (`ᘔ`/`Ɛ`) default glyphs, and a standalone `dozenal-core` crate |
| [ADR-002](adr/ADR-002-prune-unused-template-crates.md) | Accepted | Prune unused template crates and detach from `template.toml` synchronization |
