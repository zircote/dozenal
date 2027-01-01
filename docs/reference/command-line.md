---
id: 7329bf67-8869-40f3-a89d-4b3ec1be9f6e
type: semantic
created: '2027-01-01T18:00:07-05:00'
diataxis_type: reference
title: "Command line"
description: "Options, defaults, and exit codes."
---

# Command line

The command `dozenal` starts the server with one transport.

```text
dozenal TRANSPORT [OPTIONS]
dozenal TRANSPORT --help
dozenal --help
dozenal --version
```

[Understanding what keeps the server safe](../explanation/what-keeps-the-server-safe.md) holds the reasons for the most
important refusals and limits.

## Transports

`stdio` serves one client over standard input and output, and stops when the input ends or the program
gets an interrupt or terminate signal. Calls that are running when the input ends are finished first,
if that takes at most ten minutes. After a signal, they have about two seconds, and are then stopped.

`http` serves many clients at `/mcp`, until the program gets an interrupt or terminate signal. It then takes
no more requests, and gives those that run 20 seconds to finish. A client that takes more than 30 seconds to
send the headers of a request, or the next part of its body, is dropped. A request may have at most 4 MiB.

## Options

An option whose default is "Off" takes no value. An option that "can be repeated" adds one more value each time.

### Log and help

| Option | Default | Rules | Meaning |
|---|---|---|---|
| `--log-level LEVEL` | `info` | `off`, `error`, `warn`, `info`, or `debug` | The least serious events to log |
| `--log-file PATH` | Standard error | None | Add the log to this file |
| `--help` | Off | None | List the options of a transport. Without a transport, list the transports |
| `--version` | Off | Without a transport | Print the version |

### HTTP

These options are for `http`. Guide: [Serve clients over HTTP](../how-to/serve-over-http.md).
Reference: [HTTP](http.md).

| Option | Default | Rules | Meaning |
|---|---|---|---|
| `--listen ADDRESS` | `127.0.0.1:8080` | An IP address of this computer, and a port | Where the server listens. Port 0 stands for any free one, which the log names |
| `--public-url URL` | None | `https`, except on this computer | The address that clients use, such as `https://mcp.example.com/mcp`. Its host is allowed. `https` says that a proxy uses HTTPS |
| `--allow-host HOST` | None | Can be repeated | Another host that clients may ask for. Without a port, every port is allowed. `localhost`, `127.0.0.1`, `[::1]`, and a local address that `--listen` names are always allowed |
| `--allow-origin ORIGIN` | None | Can be repeated | A web page that may use the server. Without a port, it is the usual one, 443 or 80 |
| `--allow-no-authorization` | Off | None | Accept that anyone who reaches the server can use it |
| `--allow-plain-http` | Off | None | Accept that requests cross the network without encryption |

The last two are needed only when other computers can reach the server: it listens on an address that is not
local, or accepts a host that is not.

### Tools

Guide: [Add a tool](../how-to/add-a-tool.md).
Reference: [Tools](tools.md).

| Option | Default | Rules | Meaning |
|---|---|---|---|
| `--allow-writes` | Off | Needs `--audit-file` | Turn on the tools that change something |
| `--audit-file PATH` | None | Needs `--allow-writes` | Add a record of every change to this file. A new file can be read only by the user that runs the program |
| `--max-result-characters NUMBER` | 25000 | At least 1 | The longest result or error of a tool that only reads, and the longest error when a call is refused. A longer one is refused, never shortened. An error of under about 70 characters is always kept |
| `--max-calls NUMBER` | 32 | From 1 to 256 | How many tool calls may run at once. The next one is told to try again |

### Content

Guide: [Mount content](../how-to/mount-content.md).

| Option | Default | Rules | Meaning |
|---|---|---|---|
| `--content FOLDER` | None | None | Serve the files in this folder. They are read once, when the server starts |
| `--skip-bad-content` | Off | Needs `--content` | Start without the files that cannot be served, instead of stopping |

## Exit codes

| Code | Meaning |
|---|---|
| 0 | The client left, the system asked the program to stop, or it printed its help or version |
| 2 | An option is wrong or missing |
| 4 | A file cannot be used |
| 5 | The connection failed, or the address cannot be used |
| 70 | A mistake in the program |

[Errors](errors.md) describes each problem that stops the program.
