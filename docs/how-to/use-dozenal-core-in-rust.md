---
id: ba5e4370-c949-4177-9dee-3a4c36f6668f
type: procedural
created: '2027-01-01T22:59:00Z'
modified: '2027-01-01T22:59:00Z'
namespace: how-to/rust-crate
title: How to Convert Numbers and Text Blobs with dozenal-core
description: Use the dozenal-core Rust crate to convert base-10 numbers, number words, and mixed text blobs.
diataxis_type: how-to
tags:
  - how-to
  - rust
  - dozenal-core
temporal:
  '@type': TemporalMetadata
  validFrom: '2027-01-01T00:00:00Z'
  recordedAt: '2027-01-01T22:59:00Z'
  ttl: P1Y
relationships:
  - type: relates-to
    target: /reference/dozenal-api-and-tools.md
  - type: relates-to
    target: /explanation/dozenal-design-and-exact-arithmetic.md
ontology:
  '@type': OntologyReference
  id: mif-docs
  version: 1.0.0
  uri: https://mif-spec.dev/ontologies/mif-docs
entity:
  name: Convert Numbers and Text Blobs with dozenal-core
  entity_type: how-to-guide
---

# How to Convert Numbers and Text Blobs with `dozenal-core`

Use `dozenal-core` directly from a Rust crate to perform exact base-10 to base-12
conversions, translate written English number words, and rewrite mixed string
blobs.

## Prerequisites

- A Rust 2024 project with access to this workspace or a path dependency on
  `crates/dozenal-core`.

## Step 1 — Add `dozenal-core` to `Cargo.toml`

Add the dependency to your crate manifest:

```toml
[dependencies]
dozenal-core = { path = "crates/dozenal-core" }
```

## Step 2 — Convert exact numbers and fractions

Call `decimal_to_dozenal` with `FormatOptions::default()` for `ᘔ`/`Ɛ` output and
Humphrey-point fractions:

```rust
use dozenal_core::{FormatOptions, decimal_to_dozenal, dozenal_to_decimal};

let opts = FormatOptions::default();
let dozenal = decimal_to_dozenal("19.95", &opts)?;
assert_eq!(dozenal.exact, "17;Ɛ(4972)");

let back = dozenal_to_decimal("3Ɛ", &opts)?;
assert_eq!(back.decimal, "47");
```

## Step 3 — Translate written English number words

Call `translate_number_words` with your target `LexicalStyle`:

```rust
use dozenal_core::{LexicalStyle, translate_number_words};

let colloquial = translate_number_words("thirty-five", LexicalStyle::Colloquial, 8)?;
assert_eq!(colloquial, "twenty-elv");

let pendlebury = translate_number_words("Forty-Seven", LexicalStyle::Pendlebury, 8)?;
assert_eq!(pendlebury, "Threezen-Elv");
```

## Step 4 — Rewrite a whole string blob with span tracking

Call `translate_blob` with `BlobOptions`:

```rust
use dozenal_core::{BlobOptions, PercentageMode, translate_blob};

let opts = BlobOptions {
    percentage_mode: PercentageMode::Perbiqua,
    ..BlobOptions::default()
};
let result = translate_blob(
    "Order 35 bolts and forty-seven nuts at 50% off (`id = 35`).",
    &opts,
);
assert_eq!(
    result.translated,
    "Order 2Ɛ bolts and thirty-elv nuts at 60 perbiqua off (`id = 35`)."
);
```

Inspect `result.spans` to read each byte range, original text, converted output,
and protected-span marker.

## Step 5 — Verify with `cargo test`

Run your crate's test suite:

```bash
cargo test
```

Your Rust code now performs exact duodecimal conversion and text-blob
translation. Consult the
[dozenal-core Crate and Model Context Protocol (MCP) Tool Reference](../reference/dozenal-api-and-tools.md)
for all dialects, calculator functions, and unit helpers. For design rationale,
read [Why Dozenal Uses Exact Rationals, Syllabics Defaults, and Guarded Blob Translation](../explanation/dozenal-design-and-exact-arithmetic.md).
