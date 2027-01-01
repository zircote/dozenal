---
id: 38858285-1944-41f1-a08d-4dbd7597bf0c
type: semantic
created: '2027-01-01T18:00:07-05:00'
diataxis_type: reference
title: "Errors"
description: "Each problem that stops the program, and what to do."
---

# Errors

This page describes each problem that stops the program.

The program writes one problem to standard error. On a terminal that is a sentence and a fix. Anywhere else it is one
line of JSON, as RFC 9457 describes, with the address of a section on this page as its `type`:

| Field | Holds |
|---|---|
| `type` | The address of the section. It has no host while `repository` in the main `Cargo.toml` is empty |
| `title`, `status`, `exit_code` | The same for each problem of a type |
| `detail` | What happened this time |
| `suggested_fix` | `description` says what to do, and `applicability` how sure that is |
| `retry_after` | Always `null` |
| `code_actions` | Always empty |

Two pages hold the reasons: [Understanding what keeps the server safe](../explanation/what-keeps-the-server-safe.md) for the most important refusals,
and [Why the server is built from small crates](../explanation/how-the-server-is-built.md#a-problem-has-one-form) for this
form.

## usage-invalid

**The command line has a mistake.** An option is unknown, has a wrong value, or needs another option.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | correct the option; `--help` after the command lists them all |

## files-shared

**Two logs share a file.** The log and the audit log lead to the same file, pipe, or device.
Without `--log-file`, the log goes to standard error.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | give --log-file and --audit-file different files |

## output-shared

**A log would go to standard output.** Over standard input and output, the messages to the client go there. Without
`--log-file`, the log goes to standard error, so this also happens when that leads to the same place, as after `2>&1`. In a
terminal, both may go to the screen.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | give --log-file or --audit-file a file of its own |

## file-unusable

**A file cannot be used.** The file for the log or the audit log cannot be opened.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 4 | check that the folder exists and that this user may write to the file |

## key-invalid

**The key cannot be used.** The file that `--state-key-file` names cannot be read, or the key in it has fewer
than 32 bytes.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 4 | make a new one, for example with `openssl rand -hex 32` |

## certificates-invalid

**The certificates cannot be used.** The file for `--ca-file` cannot be read, holds no certificate, or
holds something else too, such as a private key or a damaged certificate.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 4 | give a PEM file that this user may read, with certificates and nothing else |

## content-invalid

**Some of the content cannot be served.** The message names every bad file in the content folder, with
the reason. If the reason is about the folder itself, `--skip-bad-content` does not help.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 4 | correct each file, or add --skip-bad-content to start without them |

## mount-invalid

**A mount cannot be used.** The message names every mount that breaks a rule, counted from 1, with what is
wrong: a source without a `sha256` digest, an unknown key, a key given twice, an unknown `type` or `kind`, a
domain that breaks the rule or that two mounts share, a `path` that has `..` or that the artifact does not
hold, or more mounts than the limit. The mounts of `--mount` or of the variable are counted first, and then
those of the file.

A fault of the file of mounts names its line and what kind of fault it is. It repeats no value and no name of
the file.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | correct each mount; the reference page of mounts lists the keys and the rules |

## artifact-invalid

**An artifact cannot be loaded.** The message names the domain of each such mount, with the reason: the layout
has no manifest with the digest, a file of it does not match its digest, a layer cannot be read, or the
artifact holds more than a limit allows. For a mount of a registry, the reason can be that skopeo cannot be
started, ended with an error, took too long, or wrote too much. For a mount with a key, the reason can also be that the key cannot be
used, or that the artifact has no valid signature under it.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 4 | name the digest that the layout lists, build the artifact again, or raise a limit; --skip-bad-content does not help |

## content-clash

**Two sources give one name.** A mount gives a resource, a prompt, or a skill that the content folder or another
part of the server gives too. The message names it. A mount puts its domain into each URI and each name, so a
file in the content folder clashes only when its path or its name starts with that domain.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | give the mount another domain, or rename the file in the content folder |

## runtime-mounts-refused

**Mounting at run time cannot be turned on.** The option `--allow-runtime-mounts` is given, and something that it
needs is missing. The message says what: no `--runtime-source` names a source that a client may mount from, a
source names nothing, has `..` in it, or is not a folder as a full path or with `./` at its start, the file of
`--runtime-key` holds no key that can be used, the tools that write are off, several copies of the program can serve
one client over the transport and `--single-instance` does not state that one copy runs, or the transport is `http`
and no `--issuer` turns authorization on. A mount at run time lives in one copy of the program only.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | name a folder of layouts with --runtime-source, add --allow-writes with --audit-file, and use the transport stdio, or http with --single-instance and --issuer; or leave out --allow-runtime-mounts |

## audit-file-missing

**No place for the audit log.** Tools that change something are on, and no audit file was given.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | add --audit-file PATH, or leave out --allow-writes |

## state-key-missing

**No key for the state of a question.** The server can ask the user questions and serves clients over HTTP,
also if only this computer can reach it, and no file with a key was given.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | make a key with `openssl rand -hex 32`, and name its file with --state-key-file |

## authorization-missing

**The server would be open to anyone.** Other computers could reach it, because of `--listen`, `--public-url`, or
`--allow-host`, and nothing checks who they are.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | use only addresses of this computer, turn authorization on, or add --allow-no-authorization to accept the risk |

## https-missing

**Requests would not be encrypted.** Other computers could reach the server, and nothing says that a proxy in
front of it uses HTTPS.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | give the https address of the proxy with --public-url, or add --allow-plain-http to accept the risk |

## public-url-missing

**The server card has no address.** The card tells clients where to connect, and no public address was given.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | give the address that clients use with --public-url |

## traces-invalid

**Traces cannot be sent with these settings.** The variables for OpenTelemetry hold headers, and the
address of the collector is neither `https` nor on this computer. Or one of the variables is not valid.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | use https for a collector that needs headers, and check the variables that start with OTEL_ |

## metrics-open

**The metrics would be open to others.** `--metrics` names an address that other computers can reach.

| Status | Exit code | What to do |
|---|---|---|
| 400 | 2 | use an address of this computer, or add --allow-open-metrics to accept the risk |

## address-unusable

**The address cannot be used.** Another program uses the port, the address is not one of this computer, or this user
may not use the port, such as one under 1024. The address can be that of `--listen` or `--metrics`.

| Status | Exit code | What to do |
|---|---|---|
| 500 | 5 | stop the other program that uses the port, or choose another address |

## no-transport

**No transport is built in.** The program was built without any Cargo feature that lets a client connect.

| Status | Exit code | What to do |
|---|---|---|
| 500 | 70 | build the program with a transport, such as the Cargo feature `stdio` or `http` |

## identity-invalid

**The program's own name cannot be used.** The name, the namespace, or the description that the program's
crate gives to the server breaks a rule for the answers of a new project. This is a mistake in the source code.

| Status | Exit code | What to do |
|---|---|---|
| 500 | 70 | correct the name, the namespace, or the description in the program's crate |

## connection-failed

**The connection failed.** The first message was an answer or a request that is not MCP, or the
connection broke.

| Status | Exit code | What to do |
|---|---|---|
| 502 | 5 | check that the client speaks MCP 2026-07-28 over this transport |

## server-fault

**The server has a fault.** It stopped while it served a client, because of a mistake in the program.

| Status | Exit code | What to do |
|---|---|---|
| 500 | 70 | start the server again, and report it with the last lines of the log |

## parts-invalid

**The parts of this server do not fit together.** Two tools or features have the same name, or the
name, version, or description of the server is not valid. This is a mistake in the source code.

| Status | Exit code | What to do |
|---|---|---|
| 500 | 70 | correct the source code of the server; `just check` finds this before a release |

## start-failed

**The program could not start.** Logging or the asynchronous runtime could not start.

| Status | Exit code | What to do |
|---|---|---|
| 500 | 70 | try again, and report it if it happens each time |
