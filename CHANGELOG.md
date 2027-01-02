# Changelog

This file follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Enable crates.io publishing for all remaining workspace crates (`dozenal-cli`, `dozenal-custom`,
  `dozenal`, `mcpref-core`, `mcpref-tools`, `mcpref-stdio`, `mcpref-http`, `mcpref-testkit`, and
  `mcpref-server`) alongside `dozenal-core`.
## [0.1.2] - 2027-01-02

### Added

- Optional `include_spans` flag (default `true`) on `dozenal_translate_text` so callers translating
  dense blobs can omit per-span audit arrays and stay within the 25,000-character MCP output cap.
- `bigint::MAX_BIT_LEN` (`8192`), `calc::MAX_EXPRESSION_LEN` (`2048`), `convert::MAX_PRECISION`
  (`256`), and `lexical::MAX_WORD_INPUT_LEN` (`1024`) bounds to prevent memory and CPU
  amplification on untrusted inputs.

### Changed

- Upgrade `doz` (`crates/dozenal-cli`) to `clap` argument parsing with `--format pretty|json`
  (retaining `--json`), direct negative-number arguments without `--`, published exit codes
  (`0`/`2`/`4`/`70`), and RFC 9457 error details on standard error.
- Hide `--allow-writes` and `--audit-file` CLI flags in `mcpref-server` when no write tools are
  registered, and update the `authorization-missing` error fix wording to reference an
  authenticating reverse proxy.
- Gate build provenance, SBOM, and security-scan attestations in `.github/workflows/release.yml`
  behind passing `test`, `conformance`, and `audit` jobs, switch `verify` from `--owner` to
  `--repo`, pin `cargo-audit@0.23.0`, align `upload-artifact` (`v7.0.2`) and `docker/login-action`
  (`v4.8.0`) pins/comments, add `Swatinem/rust-cache` across CI/release/publish workflows, scope
  `publish.yml` tests to publishable crates, and extend `scripts/container.sh` to verify both
  `dozenal` and `doz` images.
- Add SHA-pinned `Swatinem/rust-cache` to `.github/workflows/ci.yml`, run workspace tests once
  under `cargo llvm-cov` in `just gate`, and drop the duplicate Rust conformance test run from the
  `conformance` CI job.

### Fixed

- Prevent UTF-8 boundary panic in `translate_blob` when multi-byte characters follow digits (such
  as `"35€"` or `"2025—2026"`), eliminate quadratic scanning in email/protected-span matching, and
  tighten prose/date/semver/IPv4/email/code-span protection.
- Prevent stack overflow and exponential big-integer amplification in `evaluate_dozenal` by
  bounding unary/power recursion depth, expression length, token count, and intermediate bit length,
  and fix unary-minus precedence (`-2^2 = -4`).
- Prevent `u8` overflow in `analyze_pitch_classes` transposition, enforce `0..=11` bounds in
  `dozenal_pitch_class`, and accept lowercase `ɛ`, Unicode accidentals (`♯`/`♭`), and enharmonics
  (`Cb`, `B#`, `E#`, `Fb`).
- Fix `Rational::to_f64_approx` overflow/underflow when numerator and denominator bit lengths differ,
  guard `BigUint::to_radix_string` against `radix < 2`, fix exact `MAX_CYCLE_DIGITS` repetend
  detection, reject empty `()` cycles and embedded spaces in mantissas, and fix rounding carry,
  `"seventh(s)"`, `"zero hundred"`, and large-scale names in `lexical.rs`.
- Fix `feet_inches_to_dozenal` mixed-fraction parsing (`"10 1/2"`) and negative feet/inches
  round-tripping (`-2;6`, `-0;6`), and guard `convert_unit` against `f64` overflow and tiny-value
  underflow.
- Avoid double-parsing inputs in `dozenal_convert_number`.
- Matrix-scan and attest `container-scan/v1` Trivy verdicts for both `dozenal` and `doz` container
  images in `.github/workflows/release-docker.yml` using per-binary SARIF artifacts.
- Use `--repo zircote/dozenal` instead of `--owner zircote` in `SECURITY.md` attestation
  verification commands so personal-account OCI verification resolves against the repository
  endpoint.

### Removed

- Duplicate `crates/dozenal-core/examples/doz.rs` CLI example (replaced by `crates/dozenal-cli`,
  with tutorial and reference docs updated accordingly).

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

[Unreleased]: https://github.com/zircote/dozenal/compare/v0.1.2...HEAD
[0.1.2]: https://github.com/zircote/dozenal/releases/tag/v0.1.2
[0.1.1]: https://github.com/zircote/dozenal/releases/tag/v0.1.1
[0.1.0]: https://crates.io/crates/dozenal-core/0.1.0
