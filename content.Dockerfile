# The content alone, for a platform to mount as a read-only folder. Build it with the folder `content`
# as its context, for each kind of processor that will mount it. This needs Docker's containerd image store:
# docker build --platform linux/amd64,linux/arm64 --file content.Dockerfile --tag dozenal-content content
FROM scratch
# The server runs as another user, who has to be able to read files that only their owner can read here.
COPY --chmod=755 . /
