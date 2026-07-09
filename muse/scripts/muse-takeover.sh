#!/bin/bash
# Launch the diary in full-takeover mode: stop xochitl, run muse against the
# vendor e-ink engine (instant ink), ALWAYS restore xochitl on exit.
#
# Exit the diary: power button, 5-finger tap, or SIGTERM. Escape hatch if
# anything wedges: ssh rm 'systemctl start xochitl'.
#
# NOTE: no `set -e` on purpose — a mid-script failure must still fall through to
# the EXIT trap that restores xochitl. `set -u` (catch unset vars) is safe.
set -u

restore() {
    rm -f /tmp/epframebuffer.lock
    systemctl start xochitl
}
# Under the Remagic Home session host (REMAGIC_SESSION=1), xochitl is already
# stopped and the session owns its restore — skip our own stop/restart.
if [ -z "${REMAGIC_SESSION:-}" ]; then
    trap restore EXIT INT TERM
fi

# Resolve our own install directory so the bundle works wherever it lives
# (e.g. /home/root/xovi/exthome/appload/muse/ when installed via AppLoad).
HERE=$(cd "$(dirname "$0")" && pwd)

# Oracle config: put your API key in oracle.env next to this script, e.g.
#   MUSE_OPENAI_KEY=sk-...
#   MUSE_OPENAI_BASE=https://api.openai.com/v1     # optional
#   MUSE_OPENAI_MODEL=gpt-4o-mini                  # optional
# Without it, muse falls back to the pi backend (if pi is installed).
if [ -f "$HERE/oracle.env" ]; then
    set -a; . "$HERE/oracle.env"; set +a
fi

if [ -z "${REMAGIC_SESSION:-}" ]; then
    systemctl stop xochitl
fi
rm -f /tmp/epframebuffer.lock      # stale EPD lock blocks the engine
[ -z "${REMAGIC_SESSION:-}" ] && sleep 1

cd "$HERE" || { echo "muse: cannot cd to $HERE" >&2; exit 1; }
# libquill.so ships in this bundle; libqsgepaper.so (reMarkable's proprietary
# engine) comes from the device's own scenegraph plugin dir. We search the
# bundle first, then a standalone /home/root/quill install, then the plugin dir.
LD_LIBRARY_PATH="$HERE:/home/root/quill:/usr/lib/plugins/scenegraph" \
    PAPERTERM_SHELL= HOME=/home/root \
    "$HERE/muse"
echo "muse-takeover: diary closed ($?), restoring xochitl"
