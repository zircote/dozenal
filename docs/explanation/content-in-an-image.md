---
id: 7c28d25d-ee61-4d07-b3f8-b1b1e250ce6d
type: semantic
created: '2027-01-01T18:00:07-05:00'
diataxis_type: explanation
title: "Why content travels in an image of its own"
description: "What an OCI image is made of, why content travels in one of its own, and why the digest matters."
---

# Why content travels in an image of its own

Container images are known for programs. This server uses them for its content as well, which is mostly text. It
travels in an image that holds no program at all. A **registry** stores images. A **platform**, such as Docker or Kubernetes, fetches one,
and **mounts** it: it shows the files to the server as a folder.

That looks like a lot of machinery for a few pages of text. Why not copy the files into the server, or let it download them?
This page says what such an image is, what you gain by it, and when it is the wrong way.

## What an image is

OCI is the Open Container Initiative. Its standard describes an image as a few files that refer to each other:

```text
index                      one entry for each kind of processor
└── manifest               one image: its settings and its layers
    ├── configuration      the processor, and what to start
    └── layer              an archive with your files
```

Each reference is a **digest**: a number computed from the content it points to. The digest of the index covers the digests of
the manifests, and these cover the layers. So one digest at the top stands for every byte below it. If one letter in one file
changes, that digest changes too.

A **tag**, such as `1.0.0`, is only a name in the registry. Its owner can move it to another image, and nobody who uses it is told.

A content image has one layer, the archive of your folder. It has a configuration because the standard wants one, but nothing in it can
be started.

## Why text needs a processor

Text is the same on every computer, and still each image is marked with a processor. A platform that finds no entry for its own
processor refuses the image, even if it only wants the files. An image built on a Mac with Apple silicon then fails on a
cluster with x86-64 machines. The answer is to build it for both. The files are the same, so both entries point to the same
layer, and it is stored once.

The index can also have entries for `unknown/unknown`. Docker adds them. They hold notes on how the image was built, and
platforms pass over them.

## Two images, two owners

The simplest way would be to copy the content into the image of the server. That is a good choice if the same people change both, at the
same time. But then a corrected sentence needs a new build of the server, and whoever approves it has to ask what else changed.

With two images, each has its own pace and its own owner. People who write content need no Rust. The server stays as it was
tested. If new content is bad, you go back to the old digest, and the program does not change.

## Why the server does not fetch it

The server could take the address of an image and download it when it starts. That would work on every platform. We decided
against it, because the server would then need a network, a password for the registry, and code that unpacks files from outside.
That is the kind of thing that its own image is meant to leave out. The platform already does this work.

A Kubernetes ConfigMap needs no image at all, and there is nothing to build. But it is small, and it mounts its files as symbolic
links, which this server refuses. A shared folder changes at once, but then nobody can say which version a user saw.

OCI also has artifacts that are not images, and that are made for files. Platforms differ in what they do with them. An image
keeps its folders on those we checked, so the content travels in an ordinary image.

## What a digest proves, and what not

Who mounts by digest gets exactly the content that was approved. The platform compares it when it fetches the image. It does not matter then whether
somebody moved a tag, or changed the registry.

A digest does not say who made the content, or whether it is good. For the first, you can sign the image, for example with
[Cosign](https://docs.sigstore.dev/cosign/signing/signing_with_containers/), and have the platform check the signature before it starts a container.
This server does not check the signature of a mounted folder: it sees a folder, and not the image. For the second, somebody has to read the content. It can
tell a model what to do, so read it as you read code.

Two builds of the same files can have different digests, because the image also holds times and notes about the build. So approve
the image that you tested, and do not build it again for production.

## What this costs

You need a registry, a platform that can mount images, and one more build. New content needs a new container, because the server reads it once,
at the start, and it is all held in memory. For content that changes every few minutes, this is the wrong way. Code that asks the
system where the content lives fits better.

## What to take from this

The image is not there for the text. It is there for the digest, which gives a folder of files one name that nobody can move. With
that name you can approve content, replace it, and go back to it, and the server needs no part in it. The digest says that
the content is the approved one. Whether it should have been approved stays a question for a person.

## Read next

- [Mount content](../how-to/mount-content.md): do it
- [Understanding what keeps the server safe](what-keeps-the-server-safe.md): what else the server refuses, and why
- [Command line](../reference/command-line.md): the options for content
- [OCI image specification](https://github.com/opencontainers/image-spec/blob/main/spec.md), with a page for the
  [index](https://github.com/opencontainers/image-spec/blob/main/image-index.md), the
  [manifest](https://github.com/opencontainers/image-spec/blob/main/manifest.md), and the
  [layer](https://github.com/opencontainers/image-spec/blob/main/layer.md)
- [Notes on the build](https://docs.docker.com/build/metadata/attestations/), which Docker adds
