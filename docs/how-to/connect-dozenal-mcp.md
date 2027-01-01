---
id: 29bcb9e4-ff10-4967-97f1-544227962a8c
type: procedural
created: '2027-01-01T22:59:00Z'
modified: '2027-01-01T22:59:00Z'
namespace: how-to/mcp
title: How to Connect the Dozenal MCP Server to an AI Client
description: Register the compiled dozenal Model Context Protocol server over stdio in Antigravity or Claude.
diataxis_type: how-to
tags:
  - how-to
  - mcp
  - antigravity
  - claude
temporal:
  '@type': TemporalMetadata
  validFrom: '2027-01-01T00:00:00Z'
  recordedAt: '2027-01-01T22:59:00Z'
  ttl: P1Y
relationships:
  - type: relates-to
    target: /reference/dozenal-api-and-tools.md
  - type: relates-to
    target: /how-to/serve-over-http.md
ontology:
  '@type': OntologyReference
  id: mif-docs
  version: 1.0.0
  uri: https://mif-spec.dev/ontologies/mif-docs
entity:
  name: Connect the Dozenal MCP Server to an AI Client
  entity_type: how-to-guide
---

# How to Connect the Dozenal MCP Server to an AI Client

Register the compiled `dozenal` Model Context Protocol (MCP) server binary over
`stdio` so Antigravity, Claude Code, or Claude Desktop can invoke its five
duodecimal tools directly.

## Prerequisites

- Rust 1.95 or later installed and this repository checked out locally.
- An MCP client that supports revision `2026-07-28`.

## Step 1 — Build the release binary

From the repository root, compile the optimized binary:

```bash
cargo build --release
```

Confirm the executable exists at `target/release/dozenal`.

## Step 2 — Register the server in your client configuration

Add the `dozenal` entry under `mcpServers` using the absolute paths to the
release binary and the repository's `content` directory:

- **Antigravity:** `~/.gemini/config/mcp_config.json`
- **Claude Desktop (macOS):** `~/Library/Application Support/Claude/claude_desktop_config.json`
- **Claude Code (user scope):** `~/.claude.json` (or `.mcp.json` in the repository root for project scope)

```json
{
  "mcpServers": {
    "dozenal": {
      "command": "/ABSOLUTE/PATH/TO/dozenal/target/release/dozenal",
      "args": [
        "stdio",
        "--content",
        "/ABSOLUTE/PATH/TO/dozenal/content"
      ]
    }
  }
}
```

## Step 3 — Reload your client and verify tool discovery

Restart your client (or run `/mcp` in the Antigravity CLI) so it loads the new
configuration. Confirm the client lists all five tools:

- `dozenal_convert_number`
- `dozenal_translate_text`
- `dozenal_calculate`
- `dozenal_convert_units`
- `dozenal_pitch_class`

The `dozenal` MCP server is now active over `stdio`. For Streamable HTTP setup,
follow [How to serve clients over HTTP](serve-over-http.md), and consult the
[dozenal-core Crate and MCP Tool Reference](../reference/dozenal-api-and-tools.md)
for every tool's exact input and output schema.
