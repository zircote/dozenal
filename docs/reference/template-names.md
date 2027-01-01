---
id: 35c368a3-2260-41df-8f16-ddb32a7c8302
type: semantic
created: '2027-01-01T18:00:07-05:00'
diataxis_type: reference
title: "Names of the template"
description: "Each place where a project keeps the name mcpref, and each place that takes the project's own name."
---

# Names of the template

This page lists each place where a project made from the template keeps the name `mcpref`, and each place that
takes the name of the project.

The template's crates are the same in every project, so their names are too.
[Why the server is built from small crates](../explanation/how-the-server-is-built.md) describes the crates.

## Where the name `mcpref` stays

| Place | Name | Who sees it | Set in |
|---|---|---|---|
| The folders of the template's crates | `crates/mcpref-core`, `crates/mcpref-server`, and each other folder whose name starts with `mcpref-` | Developers | The template |
| The packages in `Cargo.toml` and `Cargo.lock` | `mcpref-core` and so on | Developers | The template |
| The crates in Rust code | `mcpref_core`, `mcpref_tools`, and so on, as in `use mcpref_core::Caller` | Developers | The template |
| The crates in the `justfile` | `-p mcpref-core` and so on | Developers | `template/setup.mjs`, when the project is made |
| The target of each line of the [log](logs.md), inside the program | `mcpref::event` | Nobody. The lines of the log do not hold it | `crates/mcpref-core/src/log.rs` |
| The scope of each trace | `mcpref` | Whoever reads the traces | `crates/mcpref-telemetry/src/traces.rs` |
| The sample tools, with the feature `example` | `mcpref_save_note`, `mcpref_list_notes` | Clients | `crates/mcpref-example/src/lib.rs` |
| The sample program of the server crate, which only that crate's tests start | `mcpref-server`, which calls itself `mcpref` | Nobody. A project does not build it | `crates/mcpref-server/src/main.rs` |

## What takes the name of the project

The name comes from `NAME` in `src/lib.rs` of the program's crate, unless the table says otherwise.

| Place | Form | Example for `trail-notes` |
|---|---|---|
| The program | The name of the program's crate, from its `Cargo.toml` | `trail-notes` |
| The version and the help of the program | The name | `trail-notes 0.1.0` |
| `server/discover`, and the server card | The namespace, `/`, and the name | `com.example/trail-notes` |
| The project's own tools | The name of the program's crate with `_` for each `-`, then `_` and the tool. `just new tool` writes it | `trail_notes_say_hello` |
| The metrics | The name with `_` for each `-`, then `_` and the metric | `trail_notes_requests_total` |
| The attribute `service.name` of each trace | The name | `trail-notes` |
| The environment variables of a feature | The name in upper case with `_` for each `-`, then `_` and the variable | `TRAIL_NOTES_MOUNT` |
| The project's own crates | The name of the project when it was made | `trail-notes`, `trail-notes-custom`, `trail-notes-custom-events` |
