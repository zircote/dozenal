---
id: 8fd7ced8-36b7-4519-a23c-a371f1415b87
type: procedural
created: '2027-01-01T18:00:07-05:00'
diataxis_type: how-to
title: "How to serve clients over HTTP"
description: "Let many clients use one server, safely."
---

# How to serve clients over HTTP

Do this when many clients are to use one server. It answers them at `/mcp`, with revision 2026-07-28 of Streamable HTTP.

## Prerequisites

- This project with the feature `http`, and a terminal in its root folder
- Rust, as [CONTRIBUTING.md](../../CONTRIBUTING.md) lists it, and `curl`
- To let other computers use the server, a proxy with HTTPS
- To run the server in a container, Docker

## Try it on this computer

1. Start the server:

   ```bash
   cargo run --features http -- http
   ```

2. Check that it answers. This prints `ready`:

   ```bash
   curl --fail http://127.0.0.1:8080/readyz && echo ready
   ```

3. Give your client the address `http://127.0.0.1:8080/mcp`. The client now connects.

Only programs on this computer can reach it. Requests from web pages are refused.

The commands below call the program `dozenal`. Build it with `cargo build --release` and the same `--features`, and
find it at `target/release/dozenal`.

## Let other computers use it

The server refuses to start in a way that opens it to others until you have decided about encryption and authorization.
[Understanding what keeps the server safe](../explanation/what-keeps-the-server-safe.md#it-does-not-open-by-accident) says why.

1. Put a proxy with HTTPS in front of the server, which has no HTTPS of its own. Set the proxy up to:
   - pass on the `Host` that the client sent, or a name that you allow with `--allow-host`
   - pass on `text/event-stream` answers as they come, and allow a pause of more than 15 seconds in them
   - limit how many connections one client may open, because the server does not
2. Decide who may use the server. `--allow-no-authorization` accepts that anyone who reaches the server can use
   everything it offers. Use it only on a network that you trust.
3. Start the server with the address that clients use. In place of `…`, write the options for your decision:

   ```bash
   dozenal http --listen 0.0.0.0:8080 --public-url https://mcp.example.com/mcp …
   ```

   An `https` address says that the proxy encrypts the requests. The server cannot check that, so make sure of it.
4. Connect a client from another computer to the public address. The server now answers it.

If a decision is missing, the server stops with the problem
[`authorization-missing`](../reference/errors.md#authorization-missing) or
[`https-missing`](../reference/errors.md#https-missing). Both decisions are also needed for a server at a local address
that you give a public address, or another host with `--allow-host`.

To accept a network without encryption, use `--allow-plain-http` in place of `--public-url`. Also name each host that
clients use, such as `--allow-host 192.0.2.10:8080`. Requests for any other host get the status 403.
[Command line](../reference/command-line.md) describes each option.
[HTTP](../reference/http.md) lists every path, header, status, and limit.

## Let a web page use it

1. Start the server with the origin of each page:

   ```bash
   dozenal http --allow-origin https://app.example.com
   ```

2. Open the page. The server now answers its requests. It refuses every other origin, except its own local address.

## Run it in a container

A container has a network of its own, so the server has to listen on all of its addresses. Here Docker opens
the port only to this computer.

Then build the image and run it:

1. Run both commands:

   ```bash
   docker build --tag dozenal .
   docker run --rm --read-only --cap-drop ALL --security-opt no-new-privileges \
     --publish 127.0.0.1:8080:8080 --stop-timeout 30 \
     dozenal http --listen 0.0.0.0:8080 --allow-no-authorization --allow-plain-http
   ```

2. Check that it answers, as in [Try it on this computer](#try-it-on-this-computer). The same `curl` command prints
   `ready`.

Keep `--stop-timeout 30`. The server gives running requests 20 seconds when it is told to stop, and Docker allows only 10
without this option. Kubernetes allows 30.

## Health checks

1. Let your platform ask these two paths. Both answer any `Host`, need no token, and give no reasons:

   | Path | Answer |
   |---|---|
   | `/livez` | 200 while the program runs |
   | `/readyz` | 200 while it takes requests. Once it is told to stop, it takes no new connections, and answers 503 on those that are open |

2. For Kubernetes, add this to the container:

   ```yaml
   livenessProbe:
     httpGet: { path: /livez, port: 8080 }
   readinessProbe:
     httpGet: { path: /readyz, port: 8080 }
   ```

   Kubernetes then shows the container as ready.
