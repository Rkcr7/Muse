#!/bin/sh
# AppLoad entry point for takeover mode. AppLoad runs this inside xochitl's
# world, which is about to be stopped — so detach the real launch into a
# transient systemd unit (PID-1-owned, survives xochitl) and exit immediately.
#
# Works wherever the bundle is installed: we resolve our own directory rather
# than hardcoding a path, so dropping this folder into AppLoad just works.
HERE=$(cd "$(dirname "$0")" && pwd)
# A folder-push or release-zip install can drop the executable bits; restore
# them here so Muse launches without a manual `chmod` over SSH.
chmod +x "$HERE/muse" "$HERE"/*.sh "$HERE/libquill.so" 2>/dev/null
systemctl is-active --quiet muse-takeover && exit 0
# ExecStopPost is the safety net the in-script trap can't be: it runs even if
# muse is SIGKILLed or OOM-killed, so the tablet never stays UI-less.
# (`systemctl start` on an already-running xochitl is a no-op; the leading
# "-" ignores failures.) Fall back to a plain launch if the property is
# rejected by an older systemd.
systemd-run --unit=muse-takeover --collect \
    --property="ExecStopPost=-/bin/systemctl start xochitl" \
    /bin/bash "$HERE/muse-takeover.sh" \
  || {
        # Older systemd rejected ExecStopPost. Launch plainly, then arm a tiny
        # companion unit as the crash net the in-script trap can't be: it waits
        # for muse-takeover to stop (including SIGKILL/OOM, which the trap never
        # sees) and starts xochitl, so the tablet never stays UI-less. The
        # leading sleep lets muse-takeover register before we poll; `systemctl
        # start` on an already-running xochitl is a harmless no-op.
        systemd-run --unit=muse-takeover --collect /bin/bash "$HERE/muse-takeover.sh"
        systemd-run --unit=muse-restore-xochitl --collect /bin/sh -c \
            'sleep 3; while systemctl is-active --quiet muse-takeover; do sleep 2; done; systemctl start xochitl'
    }
exit 0
