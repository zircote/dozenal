---
id: 1f440364-3813-49e9-8e70-178c0d2d52ae
type: procedural
created: '2027-01-01T18:00:07-05:00'
diataxis_type: how-to
title: "How to run the server in a container"
description: "Build a minimal image, and connect a client to it."
---

# How to run the server in a container

Do this to give the server to others as one image, or to run it with as few rights as possible.

## Prerequisites

- Docker, running
- A terminal in the root folder of this project
- An MCP client that can start a command
- For [Check the image](#check-the-image), the tools that [CONTRIBUTING.md](../../CONTRIBUTING.md) lists for `just release`

## Build the image and run it

1. Build the image for your own processor:

   ```bash
   docker build --tag dozenal .
   ```

   To choose the features, add `--build-arg FEATURES=` and a list with commas. The list replaces
   the default features, and needs at least one transport.
2. Run it with nothing that it does not need:

   ```bash
   docker run --rm --interactive --read-only --cap-drop ALL \
     --security-opt no-new-privileges --network none dozenal
   ```

   The server waits for a client on standard input. Press Ctrl+C to stop it.
3. Give your MCP client the same command. Many clients read it in this form:

   ```json
   {
     "mcpServers": {
       "dozenal": {
         "command": "docker",
         "args": [
           "run", "--rm", "--interactive", "--read-only", "--cap-drop", "ALL",
           "--security-opt", "no-new-privileges", "--network", "none", "dozenal"
         ]
       }
     }
   }
   ```

   The client now connects, and shows what the server offers.

To serve clients over HTTP, [run it on the network](serve-over-http.md#run-it-in-a-container).

Remove `--network none` if one of your tools reaches another system.

[Command line](../reference/command-line.md) lists the options that you can add at the end of the command.
[Understanding what keeps the server safe](../explanation/what-keeps-the-server-safe.md#little-to-attack) says why the image holds
only the program.

## Keep an audit log

The file system is read-only, and the program runs as user 65532. Give it a volume that this user may
write to. Docker's `tmpfs` option does that for a trial, and forgets the file at the end:

1. Before the name of the image, add `--tmpfs /audit:uid=65532,mode=0700`.
2. At the end of the command, add the transport if it is not there yet, and then
   `--allow-writes --audit-file /audit/audit.jsonl`.
3. For real use, mount a folder that belongs to user 65532 in place of `--tmpfs`, with
   `--volume /path/to/folder:/audit`.

For example, for a trial:

```bash
docker run --rm --interactive --read-only --cap-drop ALL \
  --security-opt no-new-privileges --network none \
  --tmpfs /audit:uid=65532,mode=0700 \
  dozenal stdio --allow-writes --audit-file /audit/audit.jsonl
```

Each change that a tool makes now adds two records to the file. [Logs](../reference/logs.md#the-audit-log) describes
them.

To give the server files to serve, [mount a content image](mount-content.md).

## Check the image

1. Build and check the image for x86-64 and ARM64:

   ```bash
   just container
   ```

2. Look for a line with the size for each processor, such as `ok: amd64, 9000 KiB` and `ok: arm64, 8000 KiB`. Each image then holds only the
   program, runs with these limits, answers a client, and stops when it is asked to.
