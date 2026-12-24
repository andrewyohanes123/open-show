"""Collects the Windows program with the parts of GStreamer it needs.

usage: python bundle.py <openshow.exe> <GStreamer folder> <output folder>

GStreamer looks for its plugins beside its own DLLs, in ../lib/gstreamer-1.0,
so the output keeps that layout.
"""

import shutil
import sys
from pathlib import Path

import pefile

PLUGINS = """
    app asf audioconvert audioparsers audioresample autodetect avi coreelements
    dav1d deinterlace directsound flac gio id3demux isomp4 libav matroska
    mpegpsdemux mpegtsdemux mpg123 ogg openh264 opus opusparse playback
    subparse theora typefindfunctions videoconvertscale videofilter
    videoparsersbad volume vorbis vpx wasapi wasapi2 wavparse
""".split()


def imports(file):
    image = pefile.PE(str(file), fast_load=True)
    image.parse_data_directories(
        [
            pefile.DIRECTORY_ENTRY["IMAGE_DIRECTORY_ENTRY_IMPORT"],
            pefile.DIRECTORY_ENTRY["IMAGE_DIRECTORY_ENTRY_DELAY_IMPORT"],
        ]
    )
    entries = getattr(image, "DIRECTORY_ENTRY_IMPORT", [])
    entries += getattr(image, "DIRECTORY_ENTRY_DELAY_IMPORT", [])
    return [entry.dll.decode() for entry in entries]


def main(program, gstreamer, output):
    plugins = [gstreamer / "lib/gstreamer-1.0" / f"gst{name}.dll" for name in PLUGINS]
    missing = [file.name for file in plugins if not file.exists()]
    if missing:
        sys.exit(f"GStreamer has no {', '.join(missing)}")
    scanner = gstreamer / "libexec/gstreamer-1.0/gst-plugin-scanner.exe"

    copies = {program: output / "bin/OpenShow.exe"}
    copies[scanner] = output / "libexec/gstreamer-1.0" / scanner.name
    copies |= {file: output / "lib/gstreamer-1.0" / file.name for file in plugins}
    # Everything those load, and everything that loads in turn. What GStreamer
    # does not have belongs to Windows.
    library = {file.name.lower(): file for file in (gstreamer / "bin").glob("*.dll")}
    waiting = list(copies)
    while waiting:
        for name in imports(waiting.pop()):
            file = library.get(name.lower())
            if file and file not in copies:
                copies[file] = output / "bin" / file.name
                waiting.append(file)
    for source, target in copies.items():
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
    licenses = Path(__file__).with_name("licenses")
    shutil.copytree(licenses, output / "licenses", dirs_exist_ok=True)
    size = sum(file.stat().st_size for file in output.rglob("*") if file.is_file())
    print(f"{len(copies)} files, {size / 1e6:.0f} MB")


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
