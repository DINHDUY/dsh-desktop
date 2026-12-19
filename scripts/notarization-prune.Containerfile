# Derivative desktop-bundle image for Apple notarization.
#
# The sibling sandbox image embeds node-pty prebuilds for every platform.
# Apple's notarization service deserializes archives nested inside the app
# bundle (including the bundled Linux image tar) and rejects unsigned Mach-O
# files found in them, so the darwin prebuilds must not ship inside the
# installer. This layer removes them from the Linux runtime image; the
# linux/arm64 and linux/x64 prebuilds the container actually uses are kept.
#
# Build with the published, digest-pinned base image and flatten every layer
# into one (--squash-all; a plain --squash would keep the bytes of the base
# layers, and the bundled image tar is scanned however it is layered):
#   podman build --no-cache --squash-all --platform linux/arm64 \
#     --build-arg BASE=ghcr.io/dinhduy/dsh-sandbox@sha256:<digest> \
#     -f scripts/notarization-prune.Containerfile scripts/
# Verify with a Mach-O magic scan and a digest pull before preparing resources.
ARG BASE=ghcr.io/dinhduy/dsh-sandbox:1.0.0
FROM ${BASE}
USER root
RUN rm -rf /opt/dsh/node_modules/node-pty/prebuilds/darwin-arm64 \
           /opt/dsh/node_modules/node-pty/prebuilds/darwin-x64
USER dshuser