---
id: f6bb7ebb-6fb5-4504-bf8e-85fb3d7e76fa
type: procedural
created: '2027-01-01T18:00:07-05:00'
diataxis_type: how-to
title: "How to add a tool"
description: "Give the server something new to do."
---

# How to add a tool

Do this when a model should be able to do or look up something new through your server.

## Prerequisites

- The tools that [CONTRIBUTING.md](../../CONTRIBUTING.md) lists
- A terminal in the root folder of the project

## Steps

1. Create the tool. This makes one file and adds one line to the list in
   `crates/dozenal-custom/src/lib.rs`:

   ```bash
   just new tool get_forecast
   ```

2. Open `crates/dozenal-custom/src/get_forecast.rs`. Change:
   - `DESCRIPTION`, to say when to use the tool and what it returns. A model reads it to choose the tool.
   - `Input`, to the arguments. The comment of each field becomes its description.
     Put `#[serde(deny_unknown_fields)]` on every struct and enum inside it, except a struct that flattens
     a map to keep any name. In an enum with a tag, write a variant without fields as `All {}`, not `All`:
     the server cannot see this mistake. If it cannot check a type, it does not start, and the error lists
     the rules. The comment of `Input` in `mcpref-tools` explains them, with the other mistakes that the
     server cannot see.
   - `sample`, to arguments that give a result. The safety tests use them.
   - `run`, to the work itself. In an error, say what was wrong and what to do next. The work may
     block, but the server cannot stop work that blocks.
   - `OPEN_WORLD`, to `true` if the tool reaches other systems.
3. Correct the tests at the end of the file.
4. Run the checks. The safety tests find the new tool by themselves:

   ```bash
   just check
   ```

When the checks pass, the server lists the tool as `dozenal_get_forecast`. A tool that changes something is listed only
after the operator [turns it on](#if-the-tool-changes-something).

[Understanding what keeps the server safe](../explanation/what-keeps-the-server-safe.md#a-faulty-tool-does-little-harm-to-the-others)
says why the server limits each call and refuses unknown arguments.
[Tools](../reference/tools.md) lists what a tool declares, with each rule, limit, and error.

## If the tool changes something

Implement `WriteTool` instead of `ReadTool`, here and in the `use` line, and add it with `registry.write`. It has no
`sample`. In its place you give:

- `target`: what a call changes, for the audit log, such as `event 42`. Never put private text in it.
- `stand_in`: the same tool with a harmless replacement for what it changes. The safety tests use only
  this, so make sure that it changes nothing real.

Clients see two more constants, and may ask the user because of them. Set `DESTRUCTIVE` to `false` if the tool only adds
something, and `IDEMPOTENT` to `true` if a second call with the same arguments changes nothing more.

The tool stays off until the server is started with `--allow-writes` and `--audit-file PATH`.
[Command line](../reference/command-line.md) describes both options, and
[Understanding what keeps the server safe](../explanation/what-keeps-the-server-safe.md#reading-is-on-and-changing-is-off) gives the reasons.

## If a proxy should see an argument

Over HTTP, a client can repeat an argument in a header, so that a proxy can send the call to the right place
without reading its body. Name the header on the field. This one becomes `Mcp-Param-Region`:

```rust
/// The region to look in.
#[schemars(extend("x-mcp-header" = "Region"))]
region: String,
```

The field has to be in `Input` itself, and be a text, a whole number, or a yes or no, but not an `Option`. No two
names may be the same, whatever their capital letters. Otherwise the server does not start. Never do this with
private text: proxies often log headers.

## If the tool can return a lot

If the tool only reads, a result of more than 25,000 characters is refused, not shortened. The operator can change that
number with [`--max-result-characters`](../reference/command-line.md). Add a `cursor` to `Input`, and use
`page_items` or `page_text` from `mcpref-tools`.
