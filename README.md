<p align="center">
  <img src=".github/social-preview.png" width="860"
       alt="dozenal: dark slate card showing a 12-division duodecimal dial with glyphs 0 through 9, ᘔ, and Ɛ alongside the example 35 to 2Ɛ and thirty-five to twenty-elv.">
</p>

# dozenal

[![CI](https://github.com/zircote/dozenal/actions/workflows/ci.yml/badge.svg)](https://github.com/zircote/dozenal/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://github.com/zircote/dozenal/blob/main/LICENSE)

Duodecimal (base-12) number, text-word, string-blob, and dozenal assistant.

A [Model Context Protocol](https://modelcontextprotocol.io) (MCP) server and foundational Rust crate
(`dozenal-core`) for duodecimal (base-12) conversion and tooling. The server covers revision
2026-07-28 of the MCP specification only, so older clients cannot use it.

## Foundational Rust crate (`dozenal-core`)

`crates/dozenal-core` is a pure-Rust, zero-`unsafe` library crate using `ᘔ`/`Ɛ` (`Dialect::Syllabics`)
and the Humphrey point (`;`) by default. It also supports Pitman (`↊`/`↋`), Dozenal Society of
America (DSA) ASCII (`X`/`E`), Forte (`T`/`E`), and Hex (`A`/`B`):

- **Exact rational base conversion:** integers, fractions, repeating cycles (`19.95` becomes `17;Ɛ(4972)`), rounding modes, and divisibility.
- **English number-word translation:** parses cardinals, ordinals, spoken decimals, and spoken fractions (`"thirty-five"` becomes `"twenty-elv"` or `"twozen-elv"`, `"forty-seven"` becomes `"thirty-elv"`).
- **Whole string-blob rewriting:** converts embedded digits, ordinals, fractions, percentages (`perbiqua` optional), and number words while preserving casing, form, and protected technical spans (URLs, code, hex colors, semver, IPv4).
- **Exact base-12 calculator and domain assistants:** infix rational expression evaluator, Tim-Grafut-Maz (TGM), International System of Units (SI), Imperial, and typography unit converter, carpentry feet/inches (`5' 11"` to `5;Ɛ ft`), and mod-12 music pitch-class set analysis.

## MCP tools (`dozenal-custom`)

- `dozenal_convert_number`: exact base-10 and base-12 conversion with repetends, divisibility, and verbalization.
- `dozenal_translate_text`: written number-word and whole string-blob translation with auditable span diffs.
- `dozenal_calculate`: exact rational base-12 arithmetic expression evaluator.
- `dozenal_convert_units`: TGM, SI, Imperial, and typography metrology plus carpentry feet/inches conversion.
- `dozenal_pitch_class`: mod-12 musical pitch-class set analysis (transposition, inversion, interval-class vector).

## Run it

### MCP server

```bash
cargo run -- stdio
```

This serves one client on standard input and output. To serve over Streamable HTTP locally, run `cargo run -- http --listen 127.0.0.1:8080`. See [Connect the Dozenal MCP server to an AI client](docs/how-to/connect-dozenal-mcp.md) for client setup.

Example MCP client configuration (stdio):

```json
{
  "mcpServers": {
    "dozenal": {
      "command": "/path/to/dozenal/target/release/dozenal",
      "args": ["stdio"]
    }
  }
}
```

### Quick CLI (`doz` example)

```bash
cargo run -p dozenal-core --example doz -- "thirty-five and 47"
echo "She bought 35 apples and forty-seven pears." | cargo run -p dozenal-core --example doz
cargo run -p dozenal-core --example doz -- --num 19.95
cargo run -p dozenal-core --example doz -- --calc "(2Ɛ + 1) * (1/3 + 1/6)"
```

See the [dozenal-core crate and MCP tool reference](docs/reference/dozenal-api-and-tools.md) and [first dozenal conversion tutorial](docs/tutorials/first-dozenal-conversion.md).

## Develop

```bash
just check                # the format, the lints, and the tests
just gate                 # check, then coverage and the checks that take minutes
just conformance          # MCP 2026-07-28 conformance suite (stdio + HTTP + official runner)
just release              # gate, then the checks that take longest
just new feature NAME     # add an extension
just                      # list every command
```

[CONTRIBUTING.md](CONTRIBUTING.md) lists the tools you need. [docs/README.md](docs/README.md) lists every page.

## Origin

This project was scaffolded with `cargo generate` from
[modelcontextprotocol-reference](https://github.com/modeled-information-format/modelcontextprotocol-reference)
(MIT license) and pruned to the active `stdio`, `http`, and `tools` crates (see [ADR-002](docs/adr/ADR-002-prune-unused-template-crates.md)).

## License

[MIT](LICENSE)
