# Contributing

## Set up

There are three commands that check the project. Each one holds the one before it, and takes longer.

| Command | It holds | It needs |
|---|---|---|
| `just check` | The format, the lints, the tests without the examples in the documentation, and the form of the pages and the scripts | [`rustup`](https://rustup.rs) with stable Rust, [`just`](https://just.systems), `actionlint`, ShellCheck, Node 22 or later, and the internet |
| `just gate` | `check`, then coverage of at least 90% of the lines, the minimum Rust version, the licences, the examples in the documentation, the documentation build, and two feature sets: no feature, and all of them | Also Rust 1.95, `cargo-llvm-cov` with the Rust component `llvm-tools`, and `cargo-deny` |
| `just release` | `gate`, then every feature alone, and the container | Also `openssl` if you have the feature `auth` or `input`, and a Docker that can run programs for both x86-64 and ARM64 |

`just gate` and `just release` print how long each step took. When a step fails, correct the fault, and then run
that step, each step that the correction could change, and the steps that had not run yet. Do not start again
from the top.

## Make a change

1. Branch from `main`. Never commit to `main`.
2. Write the change with its tests and its documentation.
3. Commit in the [Conventional Commits](https://www.conventionalcommits.org) style, signed.
4. Run `just gate` once on the finished work, before it merges to `main`. It has to pass. Nothing else is required.
5. Open a pull request. It is merged with a squash.
