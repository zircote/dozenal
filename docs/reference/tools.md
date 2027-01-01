---
id: 93a3864d-a55b-4635-ac7f-0c19269df863
type: semantic
created: '2027-01-01T18:00:07-05:00'
diataxis_type: reference
title: "Tools"
description: "How a tool is named and registered, its annotations, arguments, limits, results, and errors, with the options of the feature tools."
---

# Tools

The feature `tools` lets a client list the tools of the server with `tools/list`, and call one with `tools/call`.
The crate `mcpref-tools` runs each call. The tools of a project are in `crates/dozenal-custom`.

Guide: [Add a tool](../how-to/add-a-tool.md).
[Understanding what keeps the server safe](../explanation/what-keeps-the-server-safe.md#a-faulty-tool-does-little-harm-to-the-others)
holds the reasons for the limits.

## Synopsis

```text
dozenal TRANSPORT [--allow-writes --audit-file PATH] [--max-result-characters NUMBER] [--max-calls NUMBER]
```

## Options

None of these options has an environment variable. [Command line](command-line.md) lists them beside the options
of the other features.

| Option | Default | Rules | Meaning |
|---|---|---|---|
| `--allow-writes` | Off | Needs `--audit-file` | Turn on the [tools that write](#tools-that-write) |
| `--audit-file PATH` | None | Needs `--allow-writes` | Add the [audit records](logs.md#the-audit-log) to this file |
| `--max-result-characters NUMBER` | 25000 | At least 1 | The [longest result or error](#length-of-a-result) |
| `--max-calls NUMBER` | 32 | From 1 to 256 | How many [calls may run at once](#limits) |

## Kinds of tools

| Kind | Trait | Added with | Is on |
|---|---|---|---|
| A tool that only reads | `ReadTool` | `registry.read(TOOL)` | Always |
| A tool that writes | `WriteTool` | `registry.write(TOOL)` | With `--allow-writes` and `--audit-file` |

### What a tool declares

| Member | In | Default | Meaning |
|---|---|---|---|
| `NAME` | Both | None. Required | The [name](#names) |
| `DESCRIPTION` | Both | None. Required. Not empty | When to use the tool, and what it returns or changes |
| `DESTRUCTIVE` | `WriteTool` | `true` | Whether it can remove or replace something, and not only add |
| `IDEMPOTENT` | `WriteTool` | `false` | Whether a second call with the same arguments changes nothing more |
| `OPEN_WORLD` | Both | `true` | Whether it reaches systems outside this server |
| `TIME_LIMIT` | Both | 30 seconds | How long one call may take |
| `Input` | Both | None. Required | The type of the [arguments](#arguments) |
| `Output` | Both | None. Required | The type of the [result](#results) |
| `sample()` | `ReadTool` | None. Required | Arguments that give a result that is not empty, for the [safety tests](#safety-tests) |
| `target(input)` | `WriteTool` | None. Required | What a call changes, for the field `target` of the audit log. It holds no private text |
| `stand_in()` | `WriteTool` | None. Required | The same tool with a harmless replacement for what it changes, and arguments that work. The safety tests call only this |
| `run(input, context)` | Both | None. Required | The work |

A program with a tool that lacks a required member, or whose name or description breaks a rule, does not build.

## Names

| Rule | Checked |
|---|---|
| 1 to 128 characters | When the program is built |
| Only letters, digits, `_`, `-`, and `.` | When the program is built |
| No other tool has the same name | At the start. The server stops with [`parts-invalid`](errors.md#parts-invalid) |

`just new tool NAME` gives the tool the name of the project, then `_`, then `NAME`, such as `dozenal_get_forecast`.
A hyphen in the name of the project becomes `_`. The command refuses the name `register`, and a name that would
have more than 128 characters. The server does not check that a name starts with the name of the project.

## Registration

| Where | What |
|---|---|
| `crates/dozenal-custom/src/NAME.rs` | One file for each tool, with a function `register(registry: &mut Registry)` |
| `crates/dozenal-custom/src/lib.rs` | The list `mcpref_tools::tools! { … }`, with one line for each file |

The server adds the tools of the project first, and then those of the template.
`tools/list` gives the tools that are on.

## Annotations

Every tool has all four annotations.

| Annotation | `ReadTool` | `WriteTool` | Meaning here |
|---|---|---|---|
| `readOnlyHint` | `true` | `false` | The tool changes nothing |
| `destructiveHint` | `false` | `DESTRUCTIVE` | The tool can remove or replace something |
| `idempotentHint` | `true` | `IDEMPOTENT` | A second call with the same arguments changes nothing more |
| `openWorldHint` | `OPEN_WORLD` | `OPEN_WORLD` | The tool reaches systems outside this server |

## Arguments

The input of a tool is a struct that derives `Serialize`, `Deserialize`, and `JsonSchema`. The server derives the
schema of the arguments from it. The comment of each field is its description in the schema.

The server refuses an argument that the schema does not name, at any depth. It adds
`"additionalProperties": false` to the schema of the input, unless the input keeps any other name itself.

### Rules for the types inside an input

The server starts only if each type inside the input follows these rules. Otherwise it stops with
[`parts-invalid`](errors.md#parts-invalid), and the message lists the rules.

| Rule | Exception |
|---|---|
| Every struct and enum has `#[serde(deny_unknown_fields)]`. So does the input, if it holds itself | A struct that flattens a map to keep any other name must not have it |
| No enum or variant is `#[serde(untagged)]` | None |
| `#[serde(flatten)]` is only for such a map, and for a struct with named fields that flattens nothing itself | A variant of an enum never flattens a map |
| In an enum with a tag, a variant holds another type in a field with a name, as in `Has { value: Other }` | None |
| A type from a library, such as `Duration`, becomes a plain field, such as a number of seconds | A field with a schema of its own, given with `#[schemars(with = "...")]`. The server trusts that schema |
| The input itself is not a choice between forms: its schema has no `oneOf`, `anyOf`, `allOf`, or `$ref` at the top | None |

The server cannot see these mistakes:

| Mistake | Effect |
|---|---|
| A variant without fields in an enum with a tag, such as `All` | It ignores other names. `All {}` does not |
| An untagged choice between one struct and nothing | It looks like an `Option` |
| A flattened struct that flattens another one | Valid calls are refused |
| `#[serde(flatten)]` on an `Option` | A wrong value, or a wrong name deeper inside, counts as no value |
| A struct or a variant that flattens a map and has `deny_unknown_fields` | The names that it should keep are refused |
| `#[serde(alias)]` | Clients cannot see the other name |

### Arguments in a header

A field with `x-mcp-header` in its schema can be repeated by a client in the header `Mcp-Param-NAME`.
The server starts only if each such header follows these rules. Otherwise it stops with
[`parts-invalid`](errors.md#parts-invalid).

| Rule |
|---|
| The field is in the input itself |
| The field is a text, a whole number, or a yes or no, and is always there |
| The name of the header holds only characters that the name of an HTTP header can have |
| No other header of the tool has the same name, whatever its capital letters |

### Pages of a result

| Function | Cuts |
|---|---|
| `page_items(whole, cursor, size)` | One page of at most `size` items out of a list |
| `page_text(whole, cursor, size)` | One page of at most `size` characters out of a text |

Each gives the `content` of the page and `next`, the cursor of the next page. `next` is absent on the last page.
A `size` of 0 counts as 1. A cursor holds where the page starts and a digest of the whole result.

| Case | Error of the tool |
|---|---|
| The cursor cannot be read, or names a place that does not exist | `unknown cursor; start again without one` |
| The whole result is not the one that the cursor was made for | `the result changed since the last page; start again without a cursor` |

## Limits

| Limit | Default | Set with | At the limit |
|---|---|---|---|
| Time of one call | 30 seconds | `TIME_LIMIT` of the tool. No option | The call is answered with an error, and the work is told to stop |
| Calls that run at once | 32 | `--max-calls`, from 1 to 256 | The next call is refused with `the server is busy; try again in a moment` |
| Length of a result or an error | 25,000 characters | `--max-result-characters`, at least 1 | See [Length of a result](#length-of-a-result) |

Each call runs on a thread of its own. Work that blocks cannot be stopped. It is answered at its time limit, and it
keeps its place among the calls that run until it really ends.

Over the transport `stdio`, a call also ends about ten minutes after the client has closed its input.

### Length of a result

The length of a result is the larger of two numbers: the characters of its text, and the characters of its
structured part as JSON. A block that is not text counts with the length of its JSON.

| What | Over the limit |
|---|---|
| The result of a tool that only reads | Refused, never shortened. The error names the length, the limit, and the arguments of the tool |
| The result of a tool that writes | Kept |
| The error of a tool that only reads | Replaced by `the call failed, and the message has N characters where the limit is L` |
| The error of a tool that writes, from its own work | Kept |
| The error when a call is refused before the work starts | Replaced in the same way |

An error that is not longer than its replacement is always kept.

## Tools that write

| State | `tools/list` | `tools/call` |
|---|---|---|
| Without `--allow-writes` | Does not list the tool | The same answer as for a name that is not a tool |
| With `--allow-writes` and `--audit-file` | Lists the tool | Runs the tool, with two audit records |

Every call of a tool that writes has two records in the audit file. The first is written before the work starts. If
it cannot be written, the call is refused and nothing is changed. [Logs](logs.md#the-audit-log) describes the
records, their fields, and the special cases.

| Fact about the audit file | Value |
|---|---|
| How it is opened | Records are added at its end. A missing file is made |
| A new file | Only the user that runs the program can read it. On Windows, the folder decides who can read it |
| Time for the first record | The time limit of the tool. After that the call is refused with `the audit log took too long, so nothing was changed` |
| When the time limit of the work starts | After the first record is written |

## Results

| Type of `Output` | What the client gets |
|---|---|
| `Text` | One block of text |
| `Structured<T>` | The data as `structuredContent`, and the same JSON as text. The tool shows the schema of `T` as its `outputSchema` |

## Errors

An error of a tool is a result with `isError` as true and the message as one block of text. The log never holds
the message.

| Case | Answer | `outcome` of `tool_finished` |
|---|---|---|
| The name is not a tool that is on | An error of the protocol with the code `-32602` and `unknown tool: NAME`. No `tool_finished` | None |
| An argument that the tool does not have | `unknown argument 'NAME'; this tool takes …`, with the names of its arguments | `refused` |
| An argument with a wrong value | `invalid arguments at 'PLACE': …` | `refused` |
| Too many calls run | `the server is busy; try again in a moment` | `refused` |
| The first audit record cannot be written | A message that nothing was changed | `refused` |
| The first audit record takes too long | `the audit log took too long, so nothing was changed` | `timed_out` |
| The tool gives an error | The message of the tool | `error` |
| The result is too long | See [Length of a result](#length-of-a-result) | `error` |
| The work takes longer than the time limit | `the tool took too long`, and what to do next | `timed_out` |
| The client cancels the call | `the call was cancelled`, and what to do next | `cancelled` |
| The code of the tool fails | `the tool failed; this is a fault in the server`, and what to do next | `panicked` |
| A tool that writes did its work, and its result cannot be shown | `the change was made, but its result cannot be shown; do not try again` | `ok` |

What to do next, after work that was stopped:

| Tool | Added to the message |
|---|---|
| A tool that writes | `; the change may have been made, so check before you try again` |
| A tool that only reads, after its time limit | `; ask for less` |
| A tool that only reads, in the other cases | Nothing |

[Logs](logs.md#events-of-the-log) describes the event `tool_finished`.

## Cancellation

| When the client cancels | Effect |
|---|---|
| While the first audit record is written | The call ends, and nothing is changed. The second record has the outcome `cancelled` |
| While the work runs | The call ends with `the call was cancelled`. The work is told to stop through `context.cancelled` |

Work that waits with `await` stops there. Work that blocks goes on until it ends by itself, and can read
`context.cancelled` to learn that it should stop. For a tool that writes, the second audit record is written when
the work really ends.

## Safety tests

`mcpref_testkit::check` tests every tool of the registry, also those that are off. It finds the tools by itself.
It calls a tool that writes only through its `stand_in`. `just check` runs it.

| What it requires of every tool | For |
|---|---|
| All four annotations | Every tool |
| A description for each argument, also in the types inside the input. A field that holds only the name of a variant needs none | Every tool |
| A call with an unknown argument is refused, and the error names the argument | Every tool |
| A call with the sample arguments gives no error and a result that is not empty | Every tool |
| A result over the limit is refused | A tool that only reads |
| One call makes exactly two audit records | A tool that writes |
| A call is refused while the tools that write are off | A tool that writes |

## Errors at the start

| Case | Error | Exit code |
|---|---|---|
| `--audit-file` without `--allow-writes`, or a number outside its range | [`usage-invalid`](errors.md#usage-invalid) | 2 |
| `--allow-writes` without `--audit-file` | [`audit-file-missing`](errors.md#audit-file-missing) | 2 |
| The log and the audit log lead to the same place | [`files-shared`](errors.md#files-shared) | 2 |
| Over `stdio`, the audit file leads to standard output | [`output-shared`](errors.md#output-shared) | 2 |
| The audit file cannot be opened | [`file-unusable`](errors.md#file-unusable) | 4 |
| Two tools have one name, or an input breaks a rule | [`parts-invalid`](errors.md#parts-invalid) | 70 |

## Examples

A tool that only reads, with the least that it declares:

```rust
impl ReadTool for Hello {
    const NAME: &'static str = "demo_say_hello";
    const DESCRIPTION: &'static str = "Says hello.";
    type Input = Nothing;
    type Output = Text;

    fn sample() -> Nothing {
        Nothing {}
    }

    async fn run(&self, _: Nothing, _: CallContext) -> Result<Text, ToolError> {
        Ok(Text("hello".to_owned()))
    }
}
```

A server with the tools that write on:

```text
dozenal TRANSPORT --allow-writes --audit-file audit.jsonl
```
