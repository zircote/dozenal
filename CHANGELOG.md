# Changelog

This file follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Enable crates.io publishing for all remaining workspace crates (`dozenal-cli`, `dozenal-custom`,
  `dozenal`, `mcpref-core`, `mcpref-tools`, `mcpref-stdio`, `mcpref-http`, `mcpref-testkit`, and
  `mcpref-server`) alongside `dozenal-core`.

### Fixed

- Matrix-scan and attest `container-scan/v1` Trivy verdicts for both `dozenal` and `doz` container
  images in `.github/workflows/release-docker.yml` using per-binary SARIF artifacts.
- Use `--repo zircote/dozenal` instead of `--owner zircote` in `SECURITY.md` attestation
  verification commands so personal-account OCI verification resolves against the repository
  endpoint.

## [0.1.1] - 2027-01-02

### Added

- Standalone `doz` CLI binary crate (`crates/dozenal-cli`) alongside the `dozenal` MCP server
  binary, packaged as multi-platform GitHub Release archives and minimal static musl `scratch`
  container images (`ghcr.io/zircote/dozenal/dozenal` and `ghcr.io/zircote/dozenal/doz`).
- First full attested GitHub Release and OIDC crates.io Trusted Publishing (`publish.yml`) release
  for `dozenal-core`, `dozenal`, and `doz`, with SLSA provenance, CycloneDX SBOM, and fail-closed
  security/quality gate attestations (`sast/v1`, `sca/v1`, `iac-license/v1`, `secrets/v1`,
  `container-scan/v1`).

## [0.1.0] - 2027-01-02

### Added

- Initial `dozenal-core` publish to crates.io (`#![forbid(unsafe_code)]`) with exact rational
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

[Unreleased]: https://github.com/zircote/dozenal/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/zircote/dozenal/releases/tag/v0.1.1
[0.1.0]: https://crates.io/crates/dozenal-core/0.1.0
