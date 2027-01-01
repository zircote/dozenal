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

This serves one client on standard input and output.
To serve many clients, see [how to serve them over HTTP](docs/how-to/serve-over-http.md).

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

See the
[command line](docs/reference/command-line.md), and [how to run it in a container](docs/how-to/run-in-a-container.md).

## Develop

```bash
just check                # the format, the lints, and the tests
just gate                 # check, then coverage and the checks that take minutes
just release              # gate, then the checks that take longest
just new feature NAME     # add an extension
just                      # list every command
```

To give the server something new to do, [add a tool](docs/how-to/add-a-tool.md).
To serve files, [put them in the folder `content`](docs/how-to/mount-content.md).

[CONTRIBUTING.md](CONTRIBUTING.md) lists the tools you need. [docs/README.md](docs/README.md) lists every page.

## First steps

- Check `LICENSE`. This project was made from a template under the MIT license, and its notice has to stay.

This project was made with `cargo generate` from
[modelcontextprotocol-reference](https://github.com/modeled-information-format/modelcontextprotocol-reference).
To get its later fixes, [take an update from the template](docs/how-to/update-from-the-template.md).

## License

[MIT](LICENSE)
