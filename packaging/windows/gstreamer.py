"""Prepares GStreamer for building and packaging on Windows.

usage: python gstreamer.py <output folder>

Its Python packages (see requirements.txt) hold the DLLs spread over several
folders and no import libraries. This puts the DLLs into one folder, in the
layout GStreamer expects, makes the import libraries, and tells later steps of
a GitHub workflow where they are.
"""

import importlib.util
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pefile

PACKAGES = "ext_runtime libs plugins_libs plugins plugins_restricted cli".split()
# What the Rust crates call a library, and what the linker does.
LIBRARIES = {
    "GLIB_2_0": "glib-2.0",
    "GOBJECT_2_0": "gobject-2.0",
    "GIO_2_0": "gio-2.0",
    "GSTREAMER_1_0": "gstreamer-1.0",
    "GSTREAMER_BASE_1_0": "gstbase-1.0",
    "GSTREAMER_APP_1_0": "gstapp-1.0",
    "GSTREAMER_VIDEO_1_0": "gstvideo-1.0",
}


def merge(output):
    for package in PACKAGES:
        found = importlib.util.find_spec(f"gstreamer_{package}")
        source = Path(found.submodule_search_locations[0])
        for part in ("bin", "lib", "libexec"):
            if (source / part).is_dir():
                shutil.copytree(source / part, output / part, dirs_exist_ok=True)


def definitions(library):
    image = pefile.PE(str(library), fast_load=True)
    image.parse_data_directories([pefile.DIRECTORY_ENTRY["IMAGE_DIRECTORY_ENTRY_EXPORT"]])
    names = [symbol.name.decode() for symbol in image.DIRECTORY_ENTRY_EXPORT.symbols if symbol.name]
    return "\n".join([f"LIBRARY {library.name}", "EXPORTS", *names, ""])


def visual_studio_lib():
    vswhere = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
    pattern = r"VC\Tools\MSVC\**\bin\Hostx64\x64\lib.exe"
    found = subprocess.run(
        [vswhere, "-latest", "-products", "*", "-find", pattern],
        check=True, capture_output=True, text=True,
    )
    return found.stdout.splitlines()[-1]


def main(output):
    output = Path(output).resolve()
    merge(output)
    tool = visual_studio_lib()
    settings = [f"GSTREAMER_ROOT={output.as_posix()}"]
    for key, name in LIBRARIES.items():
        definition = output / "lib" / f"{name}.def"
        definition.write_text(definitions(output / "bin" / f"{name}-0.dll"))
        subprocess.run(
            [tool, "/nologo", "/machine:x64", f"/def:{definition}", f"/out:{definition.with_suffix('.lib')}"],
            check=True,
        )
        settings += [
            f"SYSTEM_DEPS_{key}_NO_PKG_CONFIG=1",
            f"SYSTEM_DEPS_{key}_LIB={name}",
            f"SYSTEM_DEPS_{key}_SEARCH_NATIVE={(output / 'lib').as_posix()}",
        ]
    with open(os.environ["GITHUB_ENV"], "a") as file:
        file.write("\n".join(settings) + "\n")
    with open(os.environ["GITHUB_PATH"], "a") as file:
        file.write(f"{output / 'bin'}\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
