# Security policy

## Report a vulnerability

Do not open a public issue. Report security vulnerabilities privately through
[GitHub private vulnerability reporting](https://github.com/zircote/dozenal/security/advisories/new).

## What this project can touch

The program reads standard input and writes standard output and standard error. It reads and writes only the files
that its options name.

Over HTTP, it opens the port that `--listen` names.

Who can read the audit log is left to you. It holds the names of callers.

HTTPS termination and connection limits are handled by the reverse proxy in front of the server.

Your own code can do more: it runs with all the rights of the program. Keep this section up to date.

## Verifying Release Artifacts

Every tagged release attests its binaries, CycloneDX SBOM, source snapshot, quality and security
gate verdicts, container image, and published `dozenal-core` `.crate` using GitHub Artifact
Attestations and Sigstore keyless signing. Prerequisites: authenticated `gh` CLI and `cosign`.

### Release binaries, SBOM, and checksums

```bash
VERSION=<X.Y.Z>
gh release download "v${VERSION}" --repo zircote/dozenal
shasum -a 256 -c "dozenal-${VERSION}-checksums.txt"

gh attestation verify "dozenal-${VERSION}-linux-amd64" \
  --repo zircote/dozenal \
  --predicate-type https://slsa.dev/provenance/v1
gh attestation verify "dozenal-${VERSION}-linux-amd64" \
  --repo zircote/dozenal \
  --predicate-type https://cyclonedx.org/bom
```

### Quality and security gate-verdict attestations

SAST (CodeQL), SCA (OSV), IaC/license (Trivy), and Secrets (Gitleaks + TruffleHog) verdicts are
signed over the published source snapshot by the central attestation seam
`modeled-information-format/.github/.github/workflows/reusable-attest-scan.yml`:

```bash
SUBJECT="dozenal-${VERSION}-source.tar.gz"
gh attestation verify "$SUBJECT" \
  --repo zircote/dozenal \
  --predicate-type https://slsa.dev/provenance/v1

for PT in sast sca iac-license secrets; do
  gh attestation verify "$SUBJECT" \
    --repo zircote/dozenal \
    --signer-workflow modeled-information-format/.github/.github/workflows/reusable-attest-scan.yml \
    --predicate-type "https://modeled-information-format.github.io/attestations/${PT}/v1"
done
```

### Container images (`ghcr.io/zircote/dozenal/<bin>`)

One minimal scratch image is published for each binary (`dozenal` MCP server and `doz` CLI):

```bash
IMAGE=ghcr.io/zircote/dozenal/dozenal   # or ghcr.io/zircote/dozenal/doz
DIGEST=$(docker buildx imagetools inspect "${IMAGE}:${VERSION}" --format '{{.Manifest.Digest}}')

gh attestation verify "oci://${IMAGE}@${DIGEST}" \
  --repo zircote/dozenal \
  --signer-workflow modeled-information-format/.github/.github/workflows/sign-and-attest.yml \
  --predicate-type https://slsa.dev/provenance/v1

cosign verify "${IMAGE}@${DIGEST}" \
  --certificate-identity-regexp '^https://github\.com/modeled-information-format/\.github/\.github/workflows/sign-and-attest\.yml@.*$' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com

gh attestation verify "oci://${IMAGE}@${DIGEST}" \
  --repo zircote/dozenal \
  --signer-workflow modeled-information-format/.github/.github/workflows/reusable-attest-scan.yml \
  --predicate-type https://modeled-information-format.github.io/attestations/container-scan/v1
```

### Published crates

All workspace crates (`dozenal-core`, `dozenal-cli`, `dozenal-custom`, `dozenal`, `mcpref-core`,
`mcpref-tools`, `mcpref-stdio`, `mcpref-http`, `mcpref-testkit`, `mcpref-server`) are attested with
SLSA provenance on every tag release:

```bash
for CRATE in \
  dozenal-core dozenal-cli dozenal-custom dozenal \
  mcpref-core mcpref-tools mcpref-stdio mcpref-http mcpref-testkit mcpref-server; do
  curl -fsSL -A 'release-check' \
    -O "https://static.crates.io/crates/${CRATE}/${CRATE}-${VERSION}.crate"
  gh attestation verify "${CRATE}-${VERSION}.crate" \
    --repo zircote/dozenal \
    --signer-workflow zircote/dozenal/.github/workflows/publish.yml \
    --predicate-type https://slsa.dev/provenance/v1
done
```
