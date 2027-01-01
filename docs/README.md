---
id: 8e5994eb-ab9b-4b32-8f9a-3037e4cc4694
type: semantic
created: '2027-01-01T18:00:07-05:00'
diataxis_type: reference
title: Documentation index
description: Where to find each page about this server.
---

# Documentation

## Tutorials

- [Convert your first numbers and text to duodecimal](tutorials/first-dozenal-conversion.md): hands-on walkthrough of `dozenal-core` and the `doz` CLI

## How to

- [Convert numbers and text blobs with `dozenal-core`](how-to/use-dozenal-core-in-rust.md): use the Rust crate for exact conversion, number words, and blob rewriting
- [Connect the Dozenal Model Context Protocol (MCP) server to an AI client](how-to/connect-dozenal-mcp.md): register `dozenal` over `stdio` in Antigravity, Claude Code, and Claude Desktop
- [Add a feature](how-to/add-a-feature.md): a crate that can be turned on and off, such as an extension
- [Take an update from the template](how-to/update-from-the-template.md): replace the template's crates with newer ones
- [Run the server in a container](how-to/run-in-a-container.md): build a minimal image, and connect a client
- [Serve clients over HTTP](how-to/serve-over-http.md): let many clients use one server, safely
- [Add a tool](how-to/add-a-tool.md): give the server something new to do
- [Mount content](how-to/mount-content.md): serve files from an image of their own

## Explanation

- [Why Dozenal uses exact rationals, Syllabics defaults, and guarded blob translation](explanation/dozenal-design-and-exact-arithmetic.md): design rationale behind base-12 exactness, glyph dialects, and prose parsing
- [Why the server is built from small crates](explanation/how-the-server-is-built.md): why there are many crates, and what happens to a request
- [Understanding what keeps the server safe](explanation/what-keeps-the-server-safe.md): why it refuses what it refuses, and what is left to you
- [Why content travels in an image of its own](explanation/content-in-an-image.md): what an Open Container Initiative (OCI) image is, and why content has one of its own

## Reference

- [`dozenal-core` crate and MCP tool reference](reference/dozenal-api-and-tools.md): dialects, lexical styles, options, units, CLI flags, and all five MCP tool schemas
- [Command line](reference/command-line.md): options, defaults, and exit codes
- [HTTP](reference/http.md): every path, header, status, check, and limit of the transport `http`
- [Tools](reference/tools.md): what a tool declares, its arguments, limits, results, and errors
- [Errors](reference/errors.md): each problem that stops the program, and what to do
- [Logs](reference/logs.md): the fields of each log
- [Names of the template](reference/template-names.md): where the name of the template stays, and what takes the name of this project

## Decisions

| Record | Status | Summary |
| --- | --- | --- |
| [ADR-001](adr/ADR-001-dozenal-core-and-dialect.md) | Accepted | Use exact rationals, Syllabics (`ᘔ`/`Ɛ`) default glyphs, and a standalone `dozenal-core` crate |
