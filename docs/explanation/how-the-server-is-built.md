---
id: dc5d8b81-1c73-4825-ae83-e337f6d94112
type: semantic
created: '2027-01-01T18:00:07-05:00'
diataxis_type: explanation
title: "Why the server is built from small crates"
description: "Why the server is many small crates around a closed core, what happens to a request, and what this costs."
---

# Why the server is built from small crates

This server speaks the Model Context Protocol (MCP), with which a model reaches tools and data. The program is small, and
still it is made of many crates. Why take that trouble? The answer helps you to judge where new code belongs, and what you
can change without a risk to the rest.

One aim explains most of it: adding something should be quick, and should not be able to weaken what is already there. These
two pull in different directions, and each part below is a way to have both.

## A core that nobody has to edit

`mcpref-core` receives every request. It does not know what a tool does or where a prompt comes from. It knows only a
small trait for each group of methods, which are the requests that a client can send, such as `ToolProvider` or `ResourceProvider`, and has a place for each. A crate
that implements the trait fills the place. An empty place means that the server does not announce the ability, and
answers its methods with "method not found".

So a new feature does not change the code that all the others depend on. If it is faulty, you look in one crate.
If you no longer want it, you leave it out, and nothing else has to be rewritten.

The simpler way would be one crate with a module for each feature. It has fewer files, and less to read at the start. But
it is then easy for one feature to use the inside of another, and after a year they can no longer be taken apart.
Between crates, that border is harder to cross: each one names the others that it uses.

The closed core has a price too. It can offer only the hooks, the places where other code can join in, that somebody thought of. If your feature needs one that is
missing, the core has to change after all. A general hook, which does not name your feature, is then the better change, because
the next feature can use it too.

## Features are chosen when you build

Each feature is a Cargo feature. What you leave out is not switched off: it is not in the program. Its code cannot be
attacked, its libraries need no updates, and no option can turn it on by mistake.

The other way is one program with everything in it, and a setting for each part. One program then serves everyone,
and a change needs no new build. This project prefers the smaller program, because a server like this often stands
between a model and systems that matter. If two teams need different features, they build two programs.

Only `mcpref-server` knows the whole list, in `features.rs`. The program's crate, `crates/dozenal`, says in its `Cargo.toml` which of
them the program is built with. The other crates hold no conditions about features, so you can read each as it is.

A project that was made from the template goes one step further: the server there does not know the features that nobody chose.
Their crates are still in the project, with the names and the files that the template gave them, but its checks build only what
the server uses. The price is that a feature cannot be added later by a command. To get one, you make a new project with it, and
move your own crates there.

## Two kinds of crates

A project that was made from the template holds two kinds of crates, and it matters which is which.

The **template's crates** are those whose names start like `mcpref-core`. They have the same names and the same bytes in
every project, also the ones that a project does not use. The **project's crates** have the project's name. They are the
program's crate, which holds the name, the description, the chosen features, and the list of what the project adds, the
crates for its own tools and events, and each crate that `just new feature` makes.

The reason is the update. A fix in the template should reach a project without a merge by hand. An earlier form of the
template gave every crate the project's name and formatted it. No crate in a project was then the same as the template's,
and nobody could tell the owner's edits from the template's. Now an update replaces the template's crates whole. It cannot
overwrite your code, because your code is in other crates.
[Take an update from the template](../how-to/update-from-the-template.md) shows the steps.

This works only while the template's crates stay as they were. So the file `template.toml` records the version of the
template and a digest of each of its crates, and `just check` fails when a crate differs from the record. The failure is
meant to be annoying: an edit there would be lost in the next update, or would stop it.

The price has three parts. You cannot repair a crate of the template in place: the fix goes to the template, and comes back
with an update. The project holds crates that it never builds. And the name of the template stays in the names of those
crates, which [Names of the template](../reference/template-names.md) lists.

## What happens to a request

A request passes several gates, and the cheap and general ones come first. The transport receives it.
Over HTTP, the transport first checks which web page and which host the request names.

Then `rmcp`, the official Rust SDK, reads the message, and refuses one that breaks the protocol. The core gives the request a
number for the log, notes who asks, and passes it to the provider, which answers it.

For a tool, this last part holds most of the work. `mcpref-tools` checks the arguments, sees that there is room for one more
call, and gives the call a thread and a time limit of its own. Only then does the code of the tool run. Its author writes the
input, the work, and the result, and cannot forget a limit, because it is not theirs to add.

## The protocol belongs to the SDK

`rmcp` does the protocol because others test and maintain it, and because the protocol changes. The project repeats
something from it only where a rule here is stricter. The cost is that the project depends on `rmcp`: what it cannot do
yet, this server often cannot do either.

## Your tools have a crate of their own

Your tools live in `dozenal-custom`, one file for each, and not beside the code that runs them. A tool can use only what its
input and its context give it, and what you add to that crate. It cannot reach into the checks around it.

It also shows a reviewer where to look. A change in `dozenal-custom` can break one tool. A change in `mcpref-tools` can affect
all of them, and deserves more care.

The input of a tool is one Rust type, and the schema that a client sees comes from it, as do the checks of each argument. A
schema written by hand could say something else than the code does.

## Little is remembered

Each request stands alone. The server keeps no session between two of them, so several copies can share the work,
unless a feature has to remember something.

This is possible because the server speaks only the version 2026-07-28 of the protocol. Older versions begin with a
handshake. To accept them as well would let more clients in, but it would bring sessions back, and a second way to connect that
has to be tested. The price is real: a client that knows only an older version cannot use this server.

## A problem has one form

A person may start the server, or a program may. Both need to know why it stopped. So each problem has one form, with a type, a
cause, and a fix, that is shown as a sentence on a terminal and as JSON anywhere else. The type is the address of a section on
the page about errors, so that a program can tell two problems apart without reading the words.

The form has a field for how long to wait before another try. It is always empty here, because waiting does not help:
somebody has to change something first.

## What this costs

There are more files than a server of this size needs, and a new feature touches several of them before it does anything. That is
why the command `just new` writes them for you. For one tool on one computer, for a week, a single file with `rmcp` is the
better choice. This structure pays off when a server lives longer, has several authors, or is open to others.

## The idea behind it all

The crates are borders. The core stays closed, so that a new feature cannot weaken the others. What you do not choose is not
there, so that it cannot be attacked. And what every feature needs is written once, away from the code that changes most. If you
wonder where new code belongs, ask who should be able to break it.

## Read next

- [Understanding what keeps the server safe](what-keeps-the-server-safe.md): the reasons behind the refusals and limits
- [Add a feature](../how-to/add-a-feature.md): do it
- [Add a tool](../how-to/add-a-tool.md): do it
- [Errors](../reference/errors.md): each problem that stops the program
