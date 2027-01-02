# AGENTS.md

Guidance for coding agents in this repository.

## What this is

A Model Context Protocol (MCP) server and foundational duodecimal library in Rust. Read `README.md`, then `docs/README.md`.

## Layout

| Path | Holds |
|---|---|
| `crates/` | Workspace crates: `dozenal-core` (standalone base-12 library), `dozenal-cli` (`doz` CLI binary), `dozenal-custom` (MCP tools), `dozenal` (server binary), and the lean `mcpref-*` runtime crates (`mcpref-core`, `mcpref-tools`, `mcpref-stdio`, `mcpref-http`, `mcpref-server`, `mcpref-testkit`) |
| `docs/` | Diátaxis tutorials, how-to guides, explanation, reference pages, and ADRs |
| `scripts/` | Task runner, feature-matrix, container, and scaffolding scripts |

## Rules

- **Check the source first.** Confirm a claim about MCP in the 2026-07-28 specification, and a claim
  about `rmcp` in the source of the pinned version, before you build on it.
- **A safety rule needs a test that fails without it.** Watch it fail first.
- **Keep the core closed.** A new feature does not edit `mcpref-core` or another feature's crate. Start
  with `just new feature NAME`.
- **Keep project logic in `dozenal-*` crates.** Put domain logic in `crates/dozenal-core` and MCP tool
  handlers in `crates/dozenal-custom`. Keep `mcpref-*` runtime crates minimal and focused on protocol
  and transport safety.
- **Log no private text.** No arguments, content, or credentials, at any level.
- **No credentials** in the repository, configuration, fixtures, or output.

## Code navigation (LSP)

- For questions about code symbols, use the LSP tool where names are ambiguous. ToolSearch with "select:LSP" loads it. Check its first answer with a text search.
- Before using LSP, set the working directory to the root of the repository or worktree that holds the code.
- Use one LSP instance per repository or worktree. Never let one instance span repositories.
- To work in another repository, use a separate session or subagent rooted there. If you cannot, say so and use text search.

## Gates

Run `just gate` once on the finished work, before it merges to `main`. Nothing else is required. Report
the real result.

The three commands are tools. Each holds the one before it. The CI workflow runs `just gate` too.

| Command | Holds | Limit |
|---|---|---|
| `just check` | The format, the lints, the tests without the examples in the documentation, and the form of the pages and the scripts | 2 minutes |
| `just gate` | `check`, then coverage, the minimum Rust version, the licences, the examples in the documentation, the documentation build, and two feature sets: no feature, and all of them | 15 minutes |
| `just release` | `gate`, then every feature alone, the conformance suite, and the container for both processors | None |

- **After a failure, do not start again from the top.** Fix it, then run the failed step, every step whose input
  the fix touched, and those that had not run yet. Each step is a recipe, such as `just coverage`. If you cannot
  tell what a step reads, run it. Report which steps ran on which commit.
- **Run one long level at a time on a computer, and keep the build folder between runs.** A new build folder
  compiles everything again.
- **A check that breaks its level's limit** is made faster or moves up a level. `gate` and `release` print the time
  of each step, and `just --time check` does so for `check`.

When behavior changes, its page changes in the same commit.
