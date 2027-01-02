---
id: 7a6e91d4-2c8b-4f53-a910-8e4c1d6b3f20
type: procedural
created: '2027-01-02T00:25:00Z'
diataxis_type: how-to
title: Release dozenal
description: Cut, rehearse, tag, and verify an attested release of dozenal and dozenal-core.
---

# Release dozenal

## Overview

This runbook takes `dozenal` from finished work on `main` to a published, attested, and verified
release across three workflows triggered by a signed `vX.Y.Z` tag:

- `.github/workflows/release.yml`: builds five platform binaries (`linux-amd64`, `linux-arm64`,
  `macos-arm64`, `macos-amd64`, `windows-amd64`) for each shippable binary (`dozenal` and `doz`),
  generates a reproducible source snapshot and CycloneDX SBOM, runs workspace tests, official MCP
  `2026-07-28` conformance, `cargo audit`, `cargo deny`, and four security/quality gate scans
  (CodeQL SAST, OSV SCA, Trivy IaC/license, Gitleaks + TruffleHog secrets), attests every binary,
  SBOM, source snapshot, and gate verdict, verifies all attestations fail-closed, and publishes the
  GitHub Release.
- `.github/workflows/publish.yml`: publishes all workspace crates (`dozenal-core`, `dozenal-cli`,
  `dozenal-custom`, `dozenal`, and the `mcpref-*` runtime crates) to `crates.io` via Trusted
  Publishing (OIDC), downloads each live `.crate` back from `static.crates.io`, verifies SHA-256
  byte equality against local `cargo package`, attests SLSA provenance, and verifies each
  attestation.
- `.github/workflows/release-docker.yml`: builds and pushes multi-arch scratch container images for
  both binaries (`ghcr.io/zircote/dozenal/dozenal` and `ghcr.io/zircote/dozenal/doz`), signs and
  attests each image through `sign-and-attest.yml`, verifies each image fail-closed, and attests the
  Trivy `container-scan/v1` verdict.

If this runbook disagrees with any workflow file, the workflow is right: update this page.

## Before you start

- `gh auth status` shows `zircote` with push access to `zircote/dozenal`.
- Git signs commits and tags (`git commit -S`, `git tag -s`).
- The GitHub Actions environment `release` exists on `zircote/dozenal`.
- The project owner is available to give an explicit yes before merging the release PR and before
  pushing the signed tag.

## Publish a new crate for the first time

`crates.io` Trusted Publishing can only be linked to a crate that already exists on `crates.io`.
Before tagging a release that publishes any new workspace crate:

1. Verify packaging locally:

   ```bash
   cargo package -p <crate> --list
   cargo publish -p <crate> --dry-run
   ```

2. Publish once by hand with a short-lived `publish-new` crates.io token, then open
   `https://crates.io/crates/<crate>/settings` and add a Trusted Publishing configuration for:
   - Repository: `zircote/dozenal`
   - Workflow filename: `publish.yml`
   - Environment: `release`
3. Confirm `.github/scripts/check-publishable.sh` exits `0`.

## When to release

Release when `[Unreleased]` in `CHANGELOG.md` holds user-visible changes and the latest CI run on
`main` passed:

```bash
gh run list --repo zircote/dozenal --branch main --limit 5
```

## Prepare and check

1. Choose the next version `X.Y.Z` by Semantic Versioning and branch from updated `main`:

   ```bash
   git fetch origin && git switch -c chore/release-X.Y.Z origin/main
   ```

2. Move `[Unreleased]` in `CHANGELOG.md` into `## [X.Y.Z] - YYYY-MM-DD`, update
   `[workspace.package].version` in `Cargo.toml` (and workspace path dependency versions), and
   verify `scripts/manifest-version.sh` and `scripts/release-notes.sh X.Y.Z` succeed.
3. Commit with a signed Conventional Commit, push, and open a pull request titled
   `chore(release): vX.Y.Z`. Wait for all required checks (`gate`, `conformance`, `pins / pin-check`,
   `secrets / secrets`, `dependencies / osv-scanner`) to pass.

## Publish

1. Get an explicit yes from the owner to merge the release PR, then squash-merge it into `main`.
2. Before the first release, or whenever a release workflow or pinned tool changed, rehearse each
   workflow as a dry run on `main` (publishes nothing and mints no attestations):

   ```bash
   gh workflow run release.yml --repo zircote/dozenal --ref main
   gh workflow run publish.yml --repo zircote/dozenal --ref main
   gh workflow run release-docker.yml --repo zircote/dozenal --ref main
   ```

3. Ask the owner for an explicit yes naming the exact tag `vX.Y.Z`, the merged commit SHA, that the
   tag is signed, and that publishing cannot be undone. Then tag and push:

   ```bash
   git tag -s vX.Y.Z -m "vX.Y.Z" <merged-commit>
   git push origin vX.Y.Z
   ```

   Never run `gh release create` by hand; `release.yml` creates the immutable release after `verify`.
4. Watch all three tag-triggered runs (`release.yml`, `publish.yml`, `release-docker.yml`):

   ```bash
   gh run list --repo zircote/dozenal --branch vX.Y.Z --limit 5
   gh run watch <run-id> --repo zircote/dozenal --exit-status
   ```

## Verify

From an empty temporary folder, download the release and run every verification command under
"Verifying Release Artifacts" in [SECURITY.md](../../SECURITY.md):

```bash
gh release download vX.Y.Z --repo zircote/dozenal
```

The release is complete when all 13 release files are present (5 platform binaries for `dozenal`,
5 platform binaries for `doz`, CycloneDX SBOM, source snapshot, and `checksums.txt`), every binary,
SBOM, source gate verdict, container image (`dozenal` and `doz`), and `dozenal-core` `.crate`
verifies cleanly, and `./dozenal-X.Y.Z-<platform> --version` and `./doz-X.Y.Z-<platform> --version`
print `X.Y.Z`.

## If something fails

| What happened | Do |
|---|---|
| A check fails before the tag | Nothing is public; fix it on the branch and re-run checks |
| A tag run fails from an outside outage before publishing | Re-run failed jobs: `gh run rerun <run-id> --failed` |
| A tag run fails from a bug in the repository | Leave the tag, fix on `main`, and cut the next patch version |
| A published release is faulty | Publish a fixed patch version, note the issue in release notes or a GitHub Security Advisory, and run `cargo yank --version X.Y.Z dozenal-core` if unsafe |

## Who to ask

| When | Whom |
|---|---|
| Before merging a release PR or pushing a tag | Project owner (`zircote`) |
| An attestation fails verification or a secret is exposed | Report immediately through [GitHub private vulnerability reporting](https://github.com/zircote/dozenal/security/advisories/new) |
