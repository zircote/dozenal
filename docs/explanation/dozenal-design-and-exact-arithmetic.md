---
id: 29fac66f-3978-448b-8763-cee2b48be4f1
type: semantic
created: '2027-01-01T22:59:00Z'
modified: '2027-01-01T22:59:00Z'
namespace: explanation/dozenal-design
title: Why Dozenal Uses Exact Rationals, Syllabics Defaults, and Guarded Blob Translation
description: Design rationale behind arbitrary-precision rationals, ᘔ/Ɛ default glyphs, lexical profiles, and guarded blob translation.
diataxis_type: explanation
tags:
  - explanation
  - dozenal
  - architecture
  - design-rationale
temporal:
  '@type': TemporalMetadata
  validFrom: '2027-01-01T00:00:00Z'
  recordedAt: '2027-01-01T22:59:00Z'
  ttl: P1Y
provenance:
  '@type': Provenance
  sourceType: user_explicit
  trustLevel: high_confidence
  wasAttributedTo:
    '@id': urn:mif:project:dozenal
    '@type': prov:Agent
citations:
  - '@type': Citation
    citationType: specification
    citationRole: source
    title: Dozenal Society of America — Dozenal Notation and TGM
    url: https://dozenal.org/
    accessed: '2027-01-01'
  - '@type': Citation
    citationType: specification
    citationRole: source
    title: Unicode 8.0 Number Forms (Pitman Digits U+218A, U+218B)
    url: https://www.unicode.org/charts/PDF/U2150.pdf
    accessed: '2027-01-01'
  - '@type': Citation
    citationType: specification
    citationRole: methodology
    title: Diátaxis — Explanation
    url: https://diataxis.fr/explanation/
    accessed: '2027-01-01'
relationships:
  - type: relates-to
    target: /reference/dozenal-api-and-tools.md
  - type: relates-to
    target: /tutorials/first-dozenal-conversion.md
  - type: relates-to
    target: /how-to/use-dozenal-core-in-rust.md
ontology:
  '@type': OntologyReference
  id: mif-docs
  version: 1.0.0
  uri: https://mif-spec.dev/ontologies/mif-docs
entity:
  name: Why Dozenal Uses Exact Rationals, Syllabics Defaults, and Guarded Blob Translation
  entity_type: explanation
---

# Why Dozenal Uses Exact Rationals, Syllabics Defaults, and Guarded Blob Translation

Converting between base 10 and base 12 looks deceptively trivial until fractions,
typography, spoken language, and real-world text blobs enter the picture. This
page explains the architectural decisions inside `dozenal-core`, the alternatives
that were rejected, and the trade-offs those choices accept.

## The base-10 to base-12 exactness asymmetry

A reduced fraction terminates in base $b$ if and only if every prime factor of
its denominator divides $b$. Because $12 = 2^2 \times 3$ and $10 = 2 \times 5$,
the two bases disagree on nearly every everyday decimal fraction. Thirds,
sixths, and ninths repeat forever in decimal yet terminate in one or two digits
in duodecimal (`1/3` becomes `0;4`, `1/9` becomes `0;14`). Conversely, finite
decimal amounts often carry a factor of $5$ in their denominator and repeat
forever in base 12. For example, `19.95` equals `399/20`, which expands in
base 12 to `17;Ɛ(4972)`.

The obvious shortcut is to parse inputs into Institute of Electrical and
Electronics Engineers (IEEE) 754 `f64` floats and multiply the fractional part
by `12`. That shortcut breaks down immediately. Binary floats cannot represent
`0.1` or `19.95` exactly, so floating-point noise leaks into trailing base-12
digits and hides true repeating cycles. To avoid both drift and extra external
dependencies, `dozenal-core` implements a small, `#![forbid(unsafe_code)]`
arbitrary-precision `BigUint` and reduced `Rational` type internally. Every
decimal string, duodecimal string, vulgar fraction, and arithmetic expression
evaluates as an exact ratio `p/q`. Remainder-cycle detection then separates
exact termination from repeating periods and bounded rounding.

## Glyph dialects and the `E`-exponent collision

Dozenal literature has never settled on a single pair of symbols for ten and
eleven. Unicode 8.0 added Isaac Pitman's turned digits `↊` (`U+218A`) and `↋`
(`U+218B`), which are the official standards of the Dozenal Society of America
(DSA) and the Dozenal Society of Great Britain. Even so, many system and
terminal fonts still omit those code points or misalign their baselines. ASCII
conventions such as `X`/`E` (DSA), `T`/`E` (Forte music theory), and `A`/`B`
(computing) render everywhere. However, `X`/`E` and `T`/`E` introduce a parsing
trap because standard `1.23E4` scientific notation collides with the digit `E`
(eleven).

`dozenal-core` resolves this tension by making `Dialect::Syllabics` (`ᘔ`/`Ɛ`)
the default output profile. These glyphs render widely while staying visually
distinct from Latin letters. The parser still accepts all five transdecimal
conventions on input and exposes Pitman, DSA ASCII, Forte, and Hex on output.
Base-12 scientific notation avoids bare `E` exponents and uses explicit markers
(`*10^`, `*12^`, `p`) instead. The Humphrey point (`;`) is used by default for
fractional separation so `0;6` cannot be misread as decimal six-tenths.

## Lexical profiles and English prose disambiguation

Translating written English numbers (`thirty-five`, `forty-seventh`) into
duodecimal exposes a genuine trade-off between readability and unambiguity.
Formal nomenclatures such as Pendlebury's `twozen-elv`, the DSA's `two-do el`,
and John Volan's Systematic Dozenal Nomenclature (`bi-unqua lev`) never collide
with base-10 vocabulary, but they read awkwardly in ordinary English prose.
Colloquial English-adapted phrasing (`twenty-elv` for `2Ɛ₁₂ = 35₁₀`,
`thirty-elv` for `3Ɛ₁₂ = 47₁₀`) preserves natural cadence at the cost of
repurposing words like *twenty* and *thirty* to mean dozens. Providing all four
styles lets callers choose fluency or strictness per use case.

Parsing English number phrases inside arbitrary text blobs introduces two subtle
ambiguities that naive word-to-number parsers get wrong:

- *Ordinals versus fractions:* In `"thirty-fifth"`, the word `"fifth"` can name
  either an ordinal suffix (`35th`) or a denominator (`1/5`). Enforcing English
  number agreement solves this. Singular denominators (`half`, `third`, `fifth`,
  `quarter`) pair only with a numerator of one, while larger numerators require
  plural forms (`thirty fifths`). That rule cleanly separates `"thirty-fifth"`
  (ordinal `2Ɛth`) from `"two fifths"` (fraction `2/5`).
- *Peer conjunctions versus compound numbers:* In `"thirty-five and
  forty-seven"`, `"and"` separates two distinct numbers, whereas in `"one
  hundred and forty-four"` it joins a scale block to its remainder. Gating
  `"and"` on an immediately preceding scale word (`hundred`, `thousand`,
  `score`, `gross`, `dozen`) prevents `"thirty-five and forty-seven"` from
  silently collapsing into `82`.

Finally, whole-blob translation must never corrupt technical identifiers. A
pre-pass shields fenced and inline code, URLs, email addresses, hex colors,
semantic versions, and IPv4 addresses before numeric scanning runs. Each
converted and skipped span is recorded in an auditable diff list.

## Why a standalone crate sits beneath the MCP server

Keeping all mathematics, linguistics, metrology, and domain helpers inside
`crates/dozenal-core` avoids Tokio, HTTP, and Model Context Protocol (MCP)
dependencies in the core library. The same exact engine serves Rust libraries,
the `doz` CLI, and the `dozenal` MCP server without duplicating logic. It also
keeps the template's `mcpref-*` crates completely closed and untouched.

To put these ideas to work, follow the hands-on
[Convert Your First Numbers and Text to Duodecimal](../tutorials/first-dozenal-conversion.md)
tutorial or integrate the crate with
[How to Convert Numbers and Text Blobs with `dozenal-core`](../how-to/use-dozenal-core-in-rust.md).
Look up exact types and limits in the
[dozenal-core Crate and MCP Tool Reference](../reference/dozenal-api-and-tools.md).
