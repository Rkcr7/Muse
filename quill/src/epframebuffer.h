// ---------------------------------------------------------------------------
// Derived from epfb-re by asivery (https://github.com/asivery) — the reMarkable
// e-ink framebuffer interposition shim.
//
//   Copyright (c) asivery
//   License:  GNU General Public License v3.0 (GPLv3)
//
// See the LICENSE file at the repository root for the full text.
// ---------------------------------------------------------------------------
#pragma once
#include <QImage>
#include <QRect>
#include <QFlags>


enum EPScreenMode {
    QualityFastest = 0,
    QualityFast = 1,
    Quality3 = 3,
    QualityFull = 4,
    Quality5 = 5,
};

// The vendor engine's public ABI changed with OS 3.30 (Codex Linux 6.1.141):
// EPContentType was dropped from swapBuffers(), so a 3.30 device exports
//   _ZN13EPFramebuffer11swapBuffersE5QRect12EPScreenMode6QFlagsINS_10UpdateFlagEE
// where 3.27 and earlier exported the four-argument form. build.sh inspects the
// pulled vendor lib and defines EPFB_QSGEPAPER_327 for the old ABI, so this one
// tree cross-builds against either device.
#ifdef EPFB_QSGEPAPER_327
enum EPContentType {
    Mono = 0,
    Color = 1,
};
#endif

class EPFramebuffer {
public:
    enum UpdateFlag {
        NoRefresh = 0,
        CompleteRefresh = 1,
    };
#ifdef EPFB_QSGEPAPER_327
    unsigned long swapBuffers(QRect param_1, EPContentType epct, EPScreenMode type, QFlags<EPFramebuffer::UpdateFlag> flags);
#else
    unsigned long swapBuffers(QRect param_1, EPScreenMode type, QFlags<EPFramebuffer::UpdateFlag> flags);
#endif
    #ifdef EPFB_INTERNAL
    static EPFramebuffer *instance();
    #endif
    static EPFramebuffer *createControlledInstance();

    // Injected:
    QImage *getAuxFramebuffer();
    QImage *getMainFramebuffer();
};

EPFramebuffer *createEPFramebuffer();
