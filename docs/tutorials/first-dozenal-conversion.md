---
id: d82b17c3-b2e5-4e12-a54b-c43039cb7806
type: procedural
created: '2027-01-01T22:59:00Z'
modified: '2027-01-01T22:59:00Z'
namespace: tutorials/getting-started
title: Convert Your First Numbers and Text to Duodecimal
description: Hands-on walkthrough of building dozenal-core and running your first base-12 conversions.
diataxis_type: tutorial
tags:
  - tutorial
  - dozenal
  - getting-started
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
  name: Convert Your First Numbers and Text to Duodecimal
  entity_type: tutorial
---

# Convert Your First Numbers and Text to Duodecimal

By the end of this tutorial, you will build `dozenal-core` and convert base-10
numbers and English number words into duodecimal (`ᘔ`/`Ɛ`). You will also
inspect an exact repeating fraction and evaluate a base-12 expression in your
terminal.

## Prerequisites

- Rust 1.95 or later installed (`rustc --version` prints a version).
- This repository checked out with your terminal in the workspace root.

## Step 1 — Build the `doz` example binary

Run:

```bash
cargo build -p dozenal-core --example doz
```

You should see Cargo compile `dozenal-core` and finish without errors.

## Step 2 — Translate a mixed phrase of digits and English number words

Run:

```bash
cargo run -q -p dozenal-core --example doz -- "She bought 35 apples and forty-seven pears."
```

You should see:

```text
She bought 2Ɛ apples and thirty-elv pears.
```

Both `35` (`2Ɛ`) and `forty-seven` (`thirty-elv`) converted in place while the
surrounding prose stayed intact.

## Step 3 — Inspect an exact repeating base-12 fraction

Run:

```bash
cargo run -q -p dozenal-core --example doz -- --num 19.95
```

You should see:

```text
dozenal:  17;Ɛ(4972)
rounded:  17;Ɛ4972497
decimal:  19.95
rational: 399/20
words:    dozen-seven dit elv four nine seven two four nine seven (approx)
```

The semicolon (`;`) marks the Humphrey point, and `(4972)` marks the exact
repeating cycle.

## Step 4 — Evaluate a base-12 arithmetic expression

Run:

```bash
cargo run -q -p dozenal-core --example doz -- --calc "(2Ɛ + 1) * (1/3 + 1/6)"
```

You should see:

```text
16 (decimal: 18)
```

## Conclusion

You built `dozenal-core` and used it to translate number words, inspect exact
repeating base-12 fractions, and evaluate base-12 arithmetic. Next, consult the
[dozenal-core Crate and Model Context Protocol (MCP) Tool Reference](../reference/dozenal-api-and-tools.md)
for every option and tool schema. You can also read
[Why Dozenal Uses Exact Rationals, Syllabics Defaults, and Guarded Blob Translation](../explanation/dozenal-design-and-exact-arithmetic.md)
for the mathematical and linguistic reasoning behind these outputs.
