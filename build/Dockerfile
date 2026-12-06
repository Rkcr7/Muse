# Cross-build toolchain for the reMarkable Paper Pro (Ferrari, aarch64).
# Ubuntu + Rust + the official reMarkable ferrari SDK (glibc 2.38 sysroot + Qt6),
# which is what the takeover build needs to link the device's vendor Qt libs.
#
# The SDK is downloaded at build time — it is NOT baked into any published image
# (reMarkable's license; not redistributable). Override the version with
#   --build-arg SDK_URL=<ferrari toolchain .sh URL>
# if a newer ferrari toolchain is published.
FROM ubuntu:24.04

# OS 3.27.0.97 ferrari toolchain. It cross-builds for 3.27 AND 3.30 devices:
# the only vendor ABI quill touches is EPFramebuffer::swapBuffers, and
# quill/build.sh picks the right signature from the libqsgepaper.so it pulls off
# the device (3.30 dropped the EPContentType argument).
# There is no published 3.30 SDK to switch to: as of 2026-12-06 the file would be
#   3.30.0.108/ferrari/remarkable-production-image-6.1.141-ferrari-public-x86_64-toolchain.sh
# (6.1.141 = the device's own Codex Linux version) and it answers 404.
# Re-check https://developer.remarkable.com/links before bumping SDK_URL.
ARG SDK_URL=https://storage.googleapis.com/remarkable-codex-toolchain/3.27.0.97/ferrari/remarkable-production-image-5.7.119-ferrari-public-x86_64-toolchain.sh
# riddle's build scripts glob ~/rm-sdk-3.26/environment-setup-* — the exact name
# is historical; install the 3.27 SDK here so those scripts work unchanged.
ARG SDK_DIR=/root/rm-sdk-3.26

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
        curl ca-certificates build-essential file xz-utils git unzip \
        python3 libssl-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*

# Rust + the aarch64-gnu target. rustc emits aarch64 objects; the SDK's
# aarch64-remarkable-linux-gcc does the actual linking (glibc 2.38 sysroot).
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y \
    && . "$HOME/.cargo/env" \
    && rustup target add aarch64-unknown-linux-gnu
ENV PATH="/root/.cargo/bin:${PATH}"

# The reMarkable ferrari SDK — a self-extracting Yocto toolchain installer.
# -y accepts defaults, -d sets the install dir. Verify the env script landed.
RUN curl -sSL "$SDK_URL" -o /tmp/rm-sdk.sh \
    && sh /tmp/rm-sdk.sh -y -d "$SDK_DIR" \
    && rm -f /tmp/rm-sdk.sh \
    && ls "$SDK_DIR"/environment-setup-*

WORKDIR /work
CMD ["/bin/bash"]
