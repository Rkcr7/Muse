#!/usr/bin/env bash
# Build a riddle-layout takeover app inside the reMarkable cross-toolchain image.
#
#   apps/muse/build/muse-build.sh <source-dir> [app-subdir]
#
# <source-dir> is a tree containing quill/ and the app dir (riddle-layout).
# [app-subdir] is the Rust app dir name (default: muse; use "riddle" to
# validate the toolchain against upstream unchanged).
#
# The container has no route to the tablet, so the proprietary vendor lib is
# pulled on the HOST (where SSH works) into <source-dir>/quill/vendor/ first.
set -euo pipefail

IMAGE=muse-xbuild:latest
HERE=$(cd "$(dirname "$0")" && pwd)
SRC=${1:?usage: muse-build.sh <source-dir-with-quill-and-app> [app-subdir]}
APP=${2:-muse}
SRC=$(cd "$SRC" && pwd)
DEVICE=${REMAGIC_HOST:-10.11.99.1}

echo "==> building toolchain image (cached after first run)"
docker build -t "$IMAGE" "$HERE"

echo "==> ensuring vendor libqsgepaper.so (pulled from device on the host)"
mkdir -p "$SRC/quill/vendor"
if [ ! -f "$SRC/quill/vendor/libqsgepaper.so" ]; then
    scp -O "root@$DEVICE:/usr/lib/plugins/scenegraph/libqsgepaper.so" "$SRC/quill/vendor/"
fi

echo "==> building quill + $APP-takeover inside the container"
# On Git Bash/MSYS the mount source must be a Windows path and MSYS must be told
# not to rewrite the ":/work" target. On real Linux, mount the path as-is.
case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*)
        MOUNT=$(cygpath -w "$SRC")
        export MSYS_NO_PATHCONV=1 ;;
    *)
        MOUNT="$SRC" ;;
esac
docker run --rm -v "${MOUNT}:/work" "$IMAGE" bash -lc "
    set -e
    # The tree may have been checked out on Windows (CRLF); the Linux kernel
    # then can't read the '#!/bin/bash' shebang. Normalize scripts to LF.
    find /work -name '*.sh' -exec sed -i 's/\r\$//' {} +
    cd /work/quill && bash build.sh
    cd /work/$APP && bash build-takeover.sh
"
echo "==> done. Binary: $SRC/$APP/target/aarch64-unknown-linux-gnu/release/$APP-takeover"
