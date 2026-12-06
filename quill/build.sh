#!/bin/bash
# Cross-build quill against the ferrari SDK (OS 3.26 toolchain).
# Prereq: ~/rm-sdk-3.26 installed; libqsgepaper.so pulled from the device into ./vendor/.
set -euo pipefail
cd "$(dirname "$0")"

SDK=~/rm-sdk-3.26
ENV=$(ls "$SDK"/environment-setup-* | head -n1)
# The SDK env script sets CC/CXX with target flags and $SDKTARGETSYSROOT.
# It refuses to load when LD_LIBRARY_PATH is set.
unset LD_LIBRARY_PATH
source "$ENV"

mkdir -p build vendor
if [ ! -f vendor/libqsgepaper.so ]; then
    echo "pulling libqsgepaper.so from device..."
    scp -O rm:/usr/lib/plugins/scenegraph/libqsgepaper.so vendor/
fi

QTINC="$SDKTARGETSYSROOT/usr/include"

# Which swapBuffers ABI does the vendor lib we pulled export?
# OS 3.30 (Codex Linux 6.1.141) dropped the EPContentType argument, so the
# device now exports swapBuffers(QRect, EPScreenMode, QFlags<UpdateFlag>);
# 3.27 and earlier export the four-argument form. The vendor lib IS the
# device's own, so its mangled symbol decides what we compile against and one
# tree cross-builds for either device.
ABI_FLAGS=""
if nm -D vendor/libqsgepaper.so | grep -q 'swapBuffersE5QRect12EPContentType'; then
    ABI_FLAGS="-DEPFB_QSGEPAPER_327"
    ABI_NAME="3.27 (QRect, EPContentType, EPScreenMode, QFlags)"
else
    ABI_NAME="3.30 (QRect, EPScreenMode, QFlags)"
fi
echo "vendor libqsgepaper swapBuffers ABI: $ABI_NAME"

# A newer device lib names Qt and libstdc++ symbols that only exist on the
# device (3.30 ships Qt 6.10.3 and libstdc++ 6.0.36; this 3.27 SDK has 6.8.2
# and 6.0.32). They resolve from the device at runtime, so the link must not
# fail on the vendor lib's own undefined references.
SHLIB_UNDEF="-Wl,--allow-shlib-undefined"

# libquill.so: epfb-re shim (QImage constructor interposition) + C ABI.
# Must be FIRST on consumers' link lines so its interposed symbols win.
# -s strips symbols at link time — this is the .so we ship, so keep it small.
$CXX -fPIC -shared -O2 -s $ABI_FLAGS $SHLIB_UNDEF \
    -I "$QTINC" -I "$QTINC/QtCore" -I "$QTINC/QtGui" \
    src/epfb.cpp src/quill_c.cpp \
    -L vendor -lqsgepaper \
    -o build/libquill.so

# scribble: the C1 latency demo.
$CC -O2 $ABI_FLAGS $SHLIB_UNDEF src/scribble.c \
    -L build -lquill \
    -L vendor -lqsgepaper \
    -lQt6Gui -lQt6Core -lstdc++ \
    -Wl,-rpath,/home/root/quill \
    -o build/scribble

# map_demo: static full-screen map + tiny partial-update footsteps.
$CC -O2 $ABI_FLAGS $SHLIB_UNDEF src/map_demo.c \
    -L build -lquill \
    -L vendor -lqsgepaper \
    -lQt6Gui -lQt6Core -lstdc++ \
    -Wl,-rpath,/home/root/quill \
    -o build/map_demo

# image_demo: render a PNG/JPEG/etc. through Qt's QImage loader.
$CXX -O2 $ABI_FLAGS $SHLIB_UNDEF \
    -I "$QTINC" -I "$QTINC/QtCore" -I "$QTINC/QtGui" \
    src/image_demo.cpp \
    -L build -lquill \
    -L vendor -lqsgepaper \
    -lQt6Gui -lQt6Core -lstdc++ \
    -Wl,-rpath,/home/root/quill \
    -o build/image_demo

# image_anim_demo: regional black/white fade animation experiment.
$CXX -O2 $ABI_FLAGS $SHLIB_UNDEF \
    -I "$QTINC" -I "$QTINC/QtCore" -I "$QTINC/QtGui" \
    src/image_anim_demo.cpp \
    -L build -lquill \
    -L vendor -lqsgepaper \
    -lQt6Gui -lQt6Core -lstdc++ \
    -Wl,-rpath,/home/root/quill \
    -o build/image_anim_demo

# gif_demo: dither animated GIF frames and partial-update changed regions.
$CXX -O2 $ABI_FLAGS $SHLIB_UNDEF \
    -I "$QTINC" -I "$QTINC/QtCore" -I "$QTINC/QtGui" \
    src/gif_demo.cpp \
    -L build -lquill \
    -L vendor -lqsgepaper \
    -lQt6Gui -lQt6Core -lstdc++ \
    -Wl,-rpath,/home/root/quill \
    -o build/gif_demo

# drawlab: no-AI live drawing experiments.
$CC -O2 $ABI_FLAGS $SHLIB_UNDEF src/drawlab.c \
    -L build -lquill \
    -L vendor -lqsgepaper \
    -lQt6Gui -lQt6Core -lstdc++ \
    -Wl,-rpath,/home/root/quill \
    -o build/drawlab

# home: Remagic Home takeover session launcher.
$CXX -O2 $ABI_FLAGS $SHLIB_UNDEF \
    -I "$QTINC" -I "$QTINC/QtCore" -I "$QTINC/QtGui" \
    src/home.cpp \
    -L build -lquill \
    -L vendor -lqsgepaper \
    -lQt6Gui -lQt6Core -lstdc++ \
    -Wl,-rpath,/home/root/quill \
    -o build/home

echo "built: build/libquill.so build/scribble build/map_demo build/image_demo build/image_anim_demo build/gif_demo build/drawlab build/home"
