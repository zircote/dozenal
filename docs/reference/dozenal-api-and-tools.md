---
id: a2c5a6a5-de76-4d8e-85c3-4c2c847cef8f
type: semantic
created: '2027-01-01T22:59:00Z'
modified: '2027-01-01T22:59:00Z'
namespace: reference/dozenal
title: dozenal-core Crate and MCP Tool Reference
description: Complete specification of dozenal-core types, dialects, lexical styles, units, CLI flags, and MCP tool schemas.
diataxis_type: reference
tags:
  - reference
  - dozenal
  - rust
  - mcp
temporal:
  '@type': TemporalMetadata
  validFrom: '2027-01-01T00:00:00Z'
  recordedAt: '2027-01-01T22:59:00Z'
  ttl: P1Y
provenance:
  '@type': Provenance
  sourceType: system_generated
  trustLevel: verified
  wasDerivedFrom:
    '@id': urn:mif:tool:dozenal-core
    '@type': prov:Entity
citations:
  - '@type': Citation
    citationType: specification
    citationRole: source
    title: Unicode 8.0 Number Forms (U+218A, U+218B)
    url: https://www.unicode.org/charts/PDF/U2150.pdf
    accessed: '2027-01-01'
  - '@type': Citation
    citationType: specification
    citationRole: methodology
    title: Diátaxis — Reference
    url: https://diataxis.fr/reference/
    accessed: '2027-01-01'
relationships:
  - type: relates-to
    target: /explanation/dozenal-design-and-exact-arithmetic.md
  - type: relates-to
    target: /how-to/use-dozenal-core-in-rust.md
  - type: relates-to
    target: /how-to/connect-dozenal-mcp.md
ontology:
  '@type': OntologyReference
  id: mif-docs
  version: 1.0.0
  uri: https://mif-spec.dev/ontologies/mif-docs
entity:
  name: dozenal-core Crate and MCP Tool Reference
  entity_type: reference-document
---

# `dozenal-core` Crate and MCP Tool Reference

Specification of the `dozenal-core` Rust crate types, the `doz` CLI
flags (`crates/dozenal-cli`), and the five Model Context Protocol (MCP) tools exposed by
`dozenal-custom`.

## Synopsis

```text
Crate:  dozenal_core::{dialect, bigint, convert, lexical, blob, calc, units, error}
CLI:    doz [OPTIONS] [TEXT...]
MCP:    dozenal_convert_number | dozenal_translate_text | dozenal_calculate
        dozenal_convert_units  | dozenal_pitch_class
```

## Dialects (`Dialect`)

| Variant (`serde`) | Ten (`10₁₀`) | Eleven (`11₁₀`) | Default |
| --- | --- | --- | --- |
| `Syllabics` (`syllabics`) | `ᘔ` (`U+1614`) | `Ɛ` (`U+0190`) | yes |
| `Pitman` (`pitman`) | `↊` (`U+218A`) | `↋` (`U+218B`) | no |
| `DsaAscii` (`dsa-ascii`) | `X` | `E` | no |
| `Forte` (`forte`) | `T` | `E` | no |
| `Hex` (`hex`) | `A` | `B` | no |

`decode_dozenal_digit` accepts `0`–`9` plus every ten/eleven glyph above (case-insensitive for ASCII letters and `ɛ`).

## Lexical styles (`LexicalStyle`)

| Variant (`serde`) | `35₁₀` (`2Ɛ₁₂`) | `47₁₀` (`3Ɛ₁₂`) | `144₁₀` (`100₁₂`) | Default |
| --- | --- | --- | --- | --- |
| `Colloquial` (`colloquial`) | `twenty-elv` | `thirty-elv` | `one gross` | yes |
| `Pendlebury` (`pendlebury`) | `twozen-elv` | `threezen-elv` | `one gro` | no |
| `Dsa` (`dsa`) | `two-do el` | `three-do el` | `one gro` | no |
| `Sdn` (`sdn`) | `bi-unqua lev` | `tri-unqua lev` | `biqua` | no |

## Formatting and blob options

| Type | Field | Type / Values | Default |
| --- | --- | --- | --- |
| `FormatOptions` | `dialect` | `Dialect` | `Dialect::Syllabics` |
| `FormatOptions` | `radix_point` | `char` | `';'` |
| `FormatOptions` | `precision` | `usize` | `8` |
| `FormatOptions` | `rounding` | `half-even` \| `half-up` \| `truncate` | `half-even` |
| `FormatOptions` | `group_size` | `Option<usize>` | `None` |
| `FormatOptions` | `group_separator` | `char` | `','` |
| `BlobOptions` | `lexical_style` | `LexicalStyle` | `LexicalStyle::Colloquial` |
| `BlobOptions` | `form_mode` | `preserve-form` \| `to-digits` \| `to-words` | `preserve-form` |
| `BlobOptions` | `percentage_mode` | `numeral-only` \| `perbiqua` | `numeral-only` |
| `BlobOptions` | `exact_repetend` | `bool` | `false` |
| `BlobOptions` | `protect_technical_spans` | `bool` | `true` |

## Supported units (`units::convert_unit`)

| Dimension | Accepted units |
| --- | --- |
| `Time` | `s`, `min`, `hr`, `tim` (`25/144 s`) |
| `Length` | `m`, `cm`, `mm`, `in`, `ft`, `yd`, `pt`, `pica`, `grafut` (`g * tim²`) |
| `Volume` | `L`, `mL`, `gal`, `volm` (`grafut³`) |
| `Mass` | `kg`, `g`, `lb`, `oz`, `maz` (`1000 kg/m³ * volm`), `emomaz` (`maz / 1728`) |
| `Energy` | `J`, `kJ`, `werg` (`maz * (grafut / tim)²`) |

`TgmGravity` selects `pendlebury` (`9.81 m/s²`, default) or `iso-standard` (`9.80665 m/s²`).

## MCP tools (`crates/dozenal-custom`)

All tools implement `ReadTool` with `OPEN_WORLD = false`, reject unknown JSON arguments (`deny_unknown_fields`), and return `Structured<T>` JSON output.

| Tool name | Required arguments | Optional arguments (defaults) | Limits |
| --- | --- | --- | --- |
| `dozenal_convert_number` | `value: String` | `from_base` (`decimal`), `dialect` (`syllabics`), `lexical_style` (`colloquial`), `precision` (`8`), `rounding` (`half-even`) | `precision <= 64`, `value.len() <= 512` |
| `dozenal_translate_text` | `text: String` | `dialect` (`syllabics`), `lexical_style` (`colloquial`), `form_mode` (`preserve-form`), `percentage_mode` (`numeral-only`), `precision` (`8`), `exact_repetend` (`false`), `protect_technical_spans` (`true`), `include_spans` (`true`) | `text.len() <= 16384` bytes, `precision <= 32` |
| `dozenal_calculate` | `expression: String` | `dialect` (`syllabics`), `precision` (`8`), `rounding` (`half-even`) | `expression.len() <= 2048` bytes, `precision <= 64`, nesting depth `<= 64`, `\|exp\| <= 2048`, `<= 8192` bits |
| `dozenal_convert_units` | depends on `mode` (`unit`: `value`, `from_unit`, `to_unit`; `feet-inches-to-dozenal`: `feet`; `dozenal-to-feet-inches`: `dozenal_feet`) | `mode` (`unit`), `inches` (`"0"`), `tgm_gravity` (`pendlebury`), `dialect` (`syllabics`), `precision` (`6`) | `precision <= 32`, finite `f64` input and result |
| `dozenal_pitch_class` | `pitches: Vec<String>` | `transpose` (`0`), `invert_index` (`0`), `dialect` (`syllabics`) | `1..=24` pitch tokens, `transpose` and `invert_index` in `0..=11` |

## `doz` CLI flags (`crates/dozenal-cli`)

| Flag | Value | Default | Description |
| --- | --- | --- | --- |
| `-n`, `--num` | none | off | Convert a single base-10 number with exact/rounded/rational/words output. |
| `-r`, `--from-dozenal` | none | off | Convert a single base-12 number back to base 10. |
| `-c`, `--calc` | none | off | Evaluate a base-12 arithmetic expression. |
| `-d`, `--dialect` | `syllabics` \| `pitman` \| `dsa-ascii` \| `forte` \| `hex` | `syllabics` | Output glyph dialect. |
| `-s`, `--style` | `colloquial` \| `pendlebury` \| `dsa` \| `sdn` | `colloquial` | Spoken/written nomenclature style. |
| `-f`, `--form` | `preserve` \| `digits` \| `words` | `preserve` | Output form mode for blob translation. |
| `-p`, `--precision` | integer | `8` | Maximum fractional digits. |
| `--perbiqua` | none | off | Convert `%` into dozenal `perbiqua` (parts per `144`). |
| `--exact` | none | off | Emit exact `(cycle)` repetends in blob output. |
| `--format` | `pretty` \| `json` | `pretty` | Output rendering format (`pretty` plain text or structured `json`). |
| `--json` | none | off | Shorthand for `--format json`. |
| `-V`, `--version` | none | off | Print the `doz` version and exit `0`. |
| `-h`, `--help` | none | off | Print usage text and exit `0`. |

Negative numeric arguments (such as `doz -n -35` or `doz -c "-2 + 1"`) are accepted directly without `--`.

### `doz` exit codes and errors

On error, `doz` writes one RFC 9457 problem to standard error (human-readable `Error:` / `Fix:` on a terminal, single-line JSON elsewhere) and exits with the corresponding code:

| Exit code | Slug | HTTP status | Meaning |
| --- | --- | --- | --- |
| `0` | — | — | Command completed with output on standard output. |
| `2` | `usage-invalid` | `400` | Unknown flag, conflicting mode, or invalid flag value. |
| `4` | `input-invalid` | `400` | Empty stdin or invalid number/expression input. |
| `70` | `internal-error` | `500` | Standard input/output or JSON serialization failure. |

#### usage-invalid

A command-line option or flag value was invalid. Fix: correct the option or value; run `doz --help` to list valid options.

#### input-invalid

Input text was missing or could not be parsed as a valid number or base-12 expression. Fix: pass valid input as arguments or via stdin.

#### internal-error

Reading standard input, serializing JSON, or writing standard output failed. Fix: check stream availability and retry.

## Boundary limits

| Constant | Value | Effect |
| --- | --- | --- |
| `bigint::MAX_EXPONENT` | `2048` | Rejects larger integer powers with `DozenalError::LimitExceeded`. |
| `bigint::MAX_BIT_LEN` | `8192` | Rejects intermediate or resulting integers wider than 8,192 bits with `DozenalError::LimitExceeded`. |
| `calc::MAX_EXPRESSION_LEN` | `2048` | Rejects arithmetic expressions longer than 2,048 bytes with `DozenalError::LimitExceeded`. |
| `convert::MAX_CYCLE_DIGITS` | `128` | Truncates repeating expansions longer than 128 digits with `...`. |
| `convert::MAX_PRECISION` | `256` | Caps rounded fractional output precision to 256 digits. |
| `convert::MAX_INPUT_LEN` | `512` | Rejects longer scalar strings with `DozenalError::LimitExceeded`. |
| `lexical::MAX_WORD_INPUT_LEN` | `1024` | Rejects longer English number-word phrases with `DozenalError::LimitExceeded`. |

## Related pages

- [Why Dozenal Uses Exact Rationals, Syllabics Defaults, and Guarded Blob Translation](../explanation/dozenal-design-and-exact-arithmetic.md)
- [How to Convert Numbers and Text Blobs with `dozenal-core`](../how-to/use-dozenal-core-in-rust.md)
- [How to Connect the Dozenal MCP Server to an AI Client](../how-to/connect-dozenal-mcp.md)
