#!/bin/sh
# Installs OpenShow for the current user, or removes it again:
#
#   ./install.sh              into ~/.local
#   PREFIX=/usr/local sudo -E ./install.sh
#   ./install.sh --remove     your songs and settings are kept
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
prefix=${PREFIX:-$HOME/.local}
program=$prefix/bin/openshow
entry=$prefix/share/applications/openshow.desktop
icon=$prefix/share/icons/hicolor/scalable/apps/openshow.svg
# Tells the desktop what .openshow files are, so a double click opens them.
filetype=$prefix/share/mime/packages/openshow.xml

refresh() {
    if command -v update-desktop-database >/dev/null; then
        update-desktop-database -q "$prefix/share/applications" || true
    fi
    if command -v update-mime-database >/dev/null && [ -d "$prefix/share/mime/packages" ]; then
        update-mime-database "$prefix/share/mime" || true
    fi
}

if [ "${1:-}" = --remove ]; then
    rm -f "$program" "$entry" "$icon" "$filetype"
    refresh
    echo "OpenShow was removed. Your library is still in ~/.local/share/openshow."
    exit
fi

if missing=$(ldd "$here/openshow" | grep 'not found'); then
    echo "Some libraries are missing; install GStreamer 1.0 and its base plugins first:" >&2
    echo "$missing" >&2
    exit 1
fi

install -Dm755 "$here/openshow" "$program"
install -Dm644 "$here/openshow.svg" "$icon"
install -Dm644 "$here/openshow.xml" "$filetype"
mkdir -p "$(dirname "$entry")"
# Desktops do not always look in ~/.local/bin, so the entry has the full path.
sed "s|^Exec=.*|Exec=\"$program\" %f|" "$here/openshow.desktop" > "$entry"
refresh
echo "OpenShow is installed as $program."

if command -v gst-inspect-1.0 >/dev/null; then
    for need in "qtdemux gst-plugins-good" "avdec_h264 gst-libav"; do
        if ! gst-inspect-1.0 --exists "${need% *}"; then
            echo "To play videos, also install the package ${need#* } (gstreamer1.0-* on Ubuntu)."
        fi
    done
fi
