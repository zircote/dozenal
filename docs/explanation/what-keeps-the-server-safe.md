---
id: 02831048-e522-4f8f-b7ff-521dad83315e
type: semantic
created: '2027-01-01T18:00:07-05:00'
diataxis_type: explanation
title: "Understanding what keeps the server safe"
description: "Which dangers the server guards against, why it refuses what it refuses, and what is left to you."
---

# Understanding what keeps the server safe

A model decides what to ask this server for, and a model can be misled by a text that it reads. So the server cannot
assume that a request is what a person wanted. It also runs code by several authors, and is set up by people who are in a
hurry. How can it be safe when it cannot know what a person wanted? This page says how the server deals with that, and where its
protection ends.

One idea returns in every part: **when something is unclear, the server refuses.** It says why, except where the reason would
help an attacker; then only the log has it. A refusal costs somebody a few minutes. The opposite mistake may never be noticed.

## It does not open by accident

A server that only this computer can reach starts without questions. As soon as others could reach it, it wants two
decisions from the operator: who may use it, and what encrypts the requests. Without both, it does not start.

A public address or the name of another host counts as reachable too, even if the server listens only on this computer. A proxy on
the same computer would otherwise open it to everyone, with no decision by anyone.

A warning in the log would be more convenient, but warnings are read after the accident. You can still accept either
risk. You do it with an option that names the risk, so that whoever reads the command sees it.

The server has no HTTPS of its own. Most platforms already have a proxy that does this, and without HTTPS here there is no
certificate and no private key to look after. The price is that the server cannot see whether the proxy does its work: it
believes what you say.

On this computer, there is a limit to know: without authorization, any program that runs here can use the server. Web
pages cannot, because the server refuses hosts and origins that it does not know. Only a page that comes from the
server's own local address may.

## Reading is on, and changing is off

A tool is either one that reads or one that writes, and its author has to say which. Tools that write are left out until the
operator turns them on. A model then cannot call them, however it was misled, because they are not there.

The server believes the author here. It cannot see that a tool marked as reading changes something. That is a point
for the review of each new tool.

When writing is on, each change has a record in the audit log **before** it is made. In a file, that record is then on disk. If you send
the records to a pipe or a device, the server cannot know whether they are kept. If the record cannot be written, the change is refused.
So a full disk stops every tool that writes. The other choice was to go on and log a warning. We decided against it, because an
audit log with gaps cannot answer the one question that it is there for.

A second record says how the change ended. It can be missing, for example when the program is killed or the disk fails. Nobody can
then tell from the log whether the change was made, so treat its outcome as unknown.

For the same reason, the server never says that a change failed when it only took too long. It says that the change may have been
made. A model that believes in a failure tries again, and then the change is made twice.

## A faulty tool does little harm to the others

Each call has a thread, a time limit, and a place among a limited number of calls. If a tool reports an error or panics, only
that call ends. A result that is too long is refused if the tool only reads, and never cut, because a model does not see that
the end is missing.

Rust can also end the whole program at the first panic, which would make it a little smaller. We decided against that,
because one faulty tool would then end the connection of every client.

The protection of the other calls has limits. A tool that waits for another system is stopped when its time is over. One that blocks its thread is not: the caller
gets an answer, but the work goes on and keeps its place. If enough of them hang, the server answers that it is busy.
All callers share these places, so one caller with many calls can also take them all. And a tool that uses up the memory
or ends the program ends it for everyone.

It also protects against mistakes, and not against malice. A tool runs inside the program, with all of its rights: it can read
each file that the program can read. Running every tool as a program of its own would be stronger, but slower, and much harder
to write tools for. So treat the code of a tool as you treat the rest of your code, and give the program few rights.

An argument that a tool does not know is refused as well, apart from a few forms of input where the server cannot tell. It looks petty, but a misspelled filter that is ignored returns
everything instead of a little. A type inside the input has to refuse such a name by itself, which is why each one says so in the
code.

## Content comes from outside, and is only read

Prompts, resources, and skills can come from an image that the platform mounts as a folder. The server does not download it.
If it did, it would need a password for the registry and code that unpacks files from outside, and both are worth attacking. The
platform already does this work, and can check that the image is the one you approved.

The server reads the folder once, at the start, and refuses every symbolic link, because one could lead out of it. If anything in it cannot be served, the
server does not start, and lists every mistake. You can accept the gaps with an option, `--skip-bad-content`. Leaving out the bad file would be friendlier at first, but a missing prompt
looks the same as one that never existed, and nobody reads the warning in the log. The price is that one bad file stops the whole
server, also when it belongs to a feature that is not built in.

The server checks the form of content, and not what it says. A prompt or a skill gives instructions to a model. Whoever may change that image
can change what the model does, so approve it as you approve code.

## Logs do not leak

The log has no field for free text. That is less comfortable when you look for a fault, but private data usually reaches a
log through a message that somebody wrote in good faith. Messages of libraries are left out for the same reason: some hold
whole requests.

The log also gives way to the work. If nobody reads it fast enough, the server goes on and the newest lines are lost. So the log
helps you to find a fault, but it does not prove that something never happened.

Over standard input and output, the messages to the client share the standard output of the program. A line of a log between them
would break the connection, so the server does not start if a log leads there.
In a terminal, where a person reads both, standard error may share the screen.

The audit log is different. It has to say who changed what, and that can be personal data, so protect its file. It never shares
one with the log, because more people may read the log, and it may be deleted sooner. It does not give way either: without a record, there is no
change. If you send it to a pipe, the server waits at the start until something reads that pipe.

## Little to attack

The container image holds the program and nothing else: no shell, no package manager, no other libraries. The program runs as a
user without special rights, and can run with a file system that it cannot change. Somebody who finds a hole in the server finds no tools there to go
on with. The cost is that you cannot open a shell in the container to look around. You depend on the logs.

## What is left to you

No server can decide these:

- **What the program may reach.** Give it only the files, the network, and the passwords that it needs.
- **What your tools do.** Text that a tool brings from outside can hold instructions for the model. The server passes it on as
  it is.
- **Who reads the audit log,** and how long you keep it.
- **HTTPS, and a limit on connections,** in the proxy in front of the server.
- **A fair share for each caller.** The limit on tool calls is one for all callers. A proxy can limit how many requests each one sends.
- **Who may change the content.**

## Where this leaves you

The server guards its borders. It refuses what is unclear, and where a risk can be accepted, it asks for a decision that anyone can
see later in the command. Inside those borders it trusts people: those who write its code, and those who set it up and run it. When you
judge a server like this one, look there first.

## Read next

- [Why the server is built from small crates](how-the-server-is-built.md): why these checks are not in your code
- [Why content travels in an image of its own](content-in-an-image.md): what the platform checks before the server reads a file
- [Security policy](../../SECURITY.md): what the program can touch
- [Run the server in a container](../how-to/run-in-a-container.md): do it
- [Serve clients over HTTP](../how-to/serve-over-http.md): do it
- [Logs](../reference/logs.md): what the server writes down
- [Errors](../reference/errors.md): each problem that stops the program
