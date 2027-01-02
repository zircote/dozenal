# Changelog

This file follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Standalone pure-Rust `dozenal-core` library crate (`#![forbid(unsafe_code)]`) with exact rational
  base-10/base-12 conversion, repeating-cycle detection, Syllabics (`ᘔ`/`Ɛ`) default glyphs plus
  Pitman, DSA ASCII, Forte, and Hex dialects, written English number-word conversion, protected
  string-blob translation, exact base-12 calculator, TGM/SI/Imperial/typography metrology,
  carpentry feet/inches conversion, mod-12 pitch-class set analysis, and the `doz` CLI example.
- Five Model Context Protocol (`2026-07-28`) tools in `dozenal-custom`: `dozenal_convert_number`,
  `dozenal_translate_text`, `dozenal_calculate`, `dozenal_convert_units`, and
  `dozenal_pitch_class`.
- End-to-end MCP `2026-07-28` conformance suite (`crates/dozenal/tests/conformance.rs` and
  `scripts/conformance.mjs`) plus a dedicated `conformance` CI job.
- Attested release, crates.io Trusted Publishing (`publish.yml`), multi-arch GHCR container
  release (`release-docker.yml`), scheduled quality-gate and RustSec audit workflows, and the
  release runbook (`docs/runbooks/release.md`).

### Removed

- Seventeen unused template crates, sample template `content/`, template-sync lock scripts, and
  non-dozenal template documentation (see `docs/adr/ADR-002-prune-unused-template-crates.md`).
