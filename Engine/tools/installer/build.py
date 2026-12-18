#!/usr/bin/env python3
"""Makes Setup for Windows out of finished files; it builds and signs nothing itself.

    build.py FOLDER --helper avalanche-setup.exe --out DIR --iscc COMMAND [--pack none] [--on-wine]
             [--unsigned-uninstaller DIR | --signed-uninstaller DIR]

FOLDER is a build's finished folder for Windows as `avalanche-publish folder` makes it (the portable archive is the same
folder packed), finished and signed once there is a certificate:

    Project Avalanche.exe, app/    the install as a player gets it
    update/installed.json          its build list (crates/ssx-update, list.rs), installed as it is
    install.json                   the archive's marker: read for its product and system; Setup writes its own
    recomplauncher.json            when the package had one: RecompLauncher's file, never installed by Setup

`--helper` is the program Setup asks about folders (crates/ssx-install); Setup carries it and never installs it.

Every file is compared with the list (size, SHA-256), and the compiler takes each by that hash, so nothing unlisted and
nothing changed since can get in. A list with a part Setup has no words for is refused.

Signing in two steps, where no signing tool runs on this machine: `--unsigned-uninstaller DIR` lets the compiler write the
uninstaller's program there and stops; it is signed elsewhere, in place; `--signed-uninstaller DIR` then makes Setup with
it. Setup itself is signed last. Both compiles need the same version, build number and Inno Setup.

Only Python's own library; the compiler is Inno Setup 7.1.1 (`--iscc`, one word or a command line).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import shlex
import subprocess
import sys
from pathlib import Path, PurePosixPath

HERE = Path(__file__).resolve().parent
LAUNCHER = "Project Avalanche.exe"
# the launcher's name in app\ while Setup puts it in (ssx-install's install.rs: staged_launcher)
STAGED = LAUNCHER + ".setup"
PLATFORM = "windows-x64"
OUTPUT = "ProjectAvalanche-windows-x64-setup"
# The optional parts Setup's page has (project-avalanche.iss, [Components]).
PARTS = ("server", "tools")
# A path of the list (crates/ssx-update/src/path.rs has the whole rule): the launcher, or plain names below app/.
PATH = re.compile(r"app(/[A-Za-z0-9][A-Za-z0-9 ._+-]{0,63}){1,3}")
VERSION = re.compile(r"(\d{1,5})\.(\d{1,5})\.(\d{1,5})(-dev)?")
# What a finished folder holds besides the listed files (avalanche-publish: finished.rs, package.rs NOT_LISTED).
BUILD_LIST = "update/installed.json"
MARKER = "install.json"
NOT_INSTALLED = (MARKER, "recomplauncher.json")


class Refused(RuntimeError):
    """The input is not what it must be."""


def read_json(path: Path) -> object:
    """A file of the folder, never through a link."""
    if path.is_symlink():
        raise Refused(f"{path}: a link")
    try:
        return json.loads(path.read_bytes())
    except (OSError, ValueError) as why:
        raise Refused(f"{path}: {why}") from None


def check_marker(folder: Path) -> None:
    """The folder is a finished one of this system: its install.json names the product and Windows."""
    marker = read_json(folder / MARKER)
    if not isinstance(marker, dict) or marker.get("format") != 1 or marker.get("product") != "project-avalanche":
        raise Refused(f"{folder / MARKER}: not the marker of a folder of Project Avalanche")
    if marker.get("platform") != PLATFORM:
        raise Refused(f"{folder / MARKER}: a folder for {marker.get('platform')!r}, not {PLATFORM}")


def read_list(path: Path) -> dict:
    """The build list, as far as Setup uses it."""
    build = read_json(path)
    if not isinstance(build, dict) or build.get("format") != 1 or build.get("platform") != PLATFORM:
        raise Refused(f"{path}: not a build list of format 1 for {PLATFORM}")
    if not isinstance(build.get("version"), str) or not VERSION.fullmatch(build["version"]):
        raise Refused(f"{path}: the version {build.get('version')!r}")
    if not isinstance(build.get("build"), int) or not 1 <= build["build"] <= 65535:
        raise Refused(f"{path}: the build number {build.get('build')!r}")
    optional = [part["id"] for part in build["parts"] if not part["required"]]
    if sorted(optional) != sorted(PARTS):
        raise Refused(f"{path}: the optional parts {optional}; Setup's page has {list(PARTS)}")
    names = set()
    for file in build["files"]:
        name = file["path"]
        if name != LAUNCHER and (not PATH.fullmatch(name) or name.endswith((".", " "))):
            raise Refused(f"{path}: the path {name!r}")
        if name.lower() in names:
            raise Refused(f"{path}: {name} twice")
        if file["part"] not in {part["id"] for part in build["parts"]}:
            raise Refused(f"{path}: {name} is of no part")
        if not re.fullmatch(r"[0-9a-f]{64}", file["sha256"]):
            raise Refused(f"{path}: {name} has no SHA-256")
        names.add(name.lower())
    if LAUNCHER.lower() not in names:
        raise Refused(f"{path}: no launcher")
    return build


def check_files(build: dict, folder: Path) -> None:
    """Every listed file is there as listed, and nothing else but the list and the files Setup does not install."""
    there = {p.relative_to(folder).as_posix() for p in folder.rglob("*") if p.is_symlink() or not p.is_dir()}
    there -= {BUILD_LIST, *NOT_INSTALLED}
    listed = {file["path"] for file in build["files"]}
    if there != listed:
        raise Refused(f"{folder}: not in the list {sorted(there - listed)}, missing {sorted(listed - there)}")
    for file in build["files"]:
        path = folder / file["path"]
        if path.is_symlink():
            raise Refused(f"{path}: a link")
        with path.open("rb") as opened:
            digest = hashlib.file_digest(opened, "sha256").hexdigest()
        if digest != file["sha256"] or path.stat().st_size != file["size"]:
            raise Refused(f"{path}: not the file of the list")


def component(build: dict, file: dict) -> str:
    return file["part"] if file["part"] in PARTS else "game"


def sizes(build: dict) -> dict[str, int]:
    """Bytes per component."""
    total = dict.fromkeys(("game", *PARTS), 0)
    for file in build["files"]:
        total[component(build, file)] += file["size"]
    return total


def quoted(text: str) -> str:
    """A parameter's value in a script ({ begins a constant there)."""
    return '"' + text.replace('"', '""').replace("{", "{{") + '"'


def file_lines(build: dict, folder: str, build_list: str) -> list[str]:
    """The [Files] lines: the launcher after everything else, and the list, which says what is there, last.

    Inno Setup writes a file through a temporary one beside it (is-<10 letters>.tmp), which a Setup that is killed leaves
    behind. The launcher therefore goes into app\\ as STAGED, where such a file is ours, and PlaceLauncher (folder.iss)
    moves it to its place in one step."""
    lines = []
    for file in sorted(build["files"], key=lambda file: (file["path"] == LAUNCHER, file["path"])):
        path = PurePosixPath(file["path"])
        target = "{app}" + "".join(f"\\{part}" for part in path.parts[:-1])
        source = folder + "\\" + "\\".join(path.parts)
        where = f'DestDir: "{target}"'
        if file["path"] == LAUNCHER:
            where = f'DestDir: "{{app}}\\app"; DestName: "{STAGED}"; AfterInstall: PlaceLauncher'
        lines.append(
            f"Source: {quoted(source)}; {where}; Components: {component(build, file)}; "
            f'Hash: "{file["sha256"]}"; Flags: ignoreversion uninsneveruninstall'
        )
    lines.append(
        f'Source: {quoted(build_list)}; DestDir: "{{app}}\\update"; DestName: "installed.json"; '
        "Flags: ignoreversion uninsneveruninstall"
    )
    return lines


def script(build: dict, places: dict[str, str], pack: str) -> str:
    """The script the compiler gets: the numbers of this build, then project-avalanche.iss."""
    numbers = VERSION.fullmatch(build["version"])
    bytes_of = sizes(build)
    defines = {
        "Version": build["version"],
        "FileVersion": ".".join([*numbers.groups()[:3], str(build["build"])]),
        "GameBytes": str(bytes_of["game"]),
        "ServerBytes": str(bytes_of["server"]),
        "ToolsBytes": str(bytes_of["tools"]),
        "LargestBytes": str(max(file["size"] for file in build["files"])),
        "Pack": pack,
        "OutputName": OUTPUT,
        **places,
    }
    for name, value in defines.items():
        if '"' in value or "\n" in value:
            raise Refused(f"{name}: {value!r} cannot stand in a script")
    lines = [f'#define {name} "{value}"' for name, value in defines.items()]
    return "\n".join([*lines, f'#include "{places["SourceFolder"]}\\project-avalanche.iss"', ""])


def windows_path(path: Path, on_wine: bool) -> str:
    text = str(path.resolve())
    return "Z:" + text.replace("/", "\\") if on_wine else text


def main(words: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=Path, help="the build's finished folder for Windows")
    parser.add_argument("--helper", type=Path, required=True, help="avalanche-setup.exe: carried in Setup, not installed")
    parser.add_argument("--out", type=Path, required=True, help="the folder Setup is written to")
    parser.add_argument("--iscc", required=True, help="Inno Setup's compiler ISCC.exe, with words before it if needed")
    parser.add_argument("--pack", default="lzma2/max", help="Inno Setup's Compression (none for a quick trial)")
    parser.add_argument("--on-wine", action="store_true", help="the compiler runs in Wine: paths are given as Z:\\…")
    two = parser.add_mutually_exclusive_group()
    two.add_argument("--unsigned-uninstaller", type=Path, metavar="DIR")
    two.add_argument("--signed-uninstaller", type=Path, metavar="DIR")
    args = parser.parse_args(words)
    try:
        return make(args)
    except Refused as why:
        print(f"refused: {why}", file=sys.stderr)
        return 1


def make(args: argparse.Namespace) -> int:
    files, helper = args.folder, args.helper
    build_list = files / BUILD_LIST
    build = read_list(build_list)
    check_marker(files)
    check_files(build, files)
    if not helper.is_file():
        raise Refused(f"{helper} is missing")
    args.out.mkdir(parents=True, exist_ok=True)

    def place(path: Path) -> str:
        return windows_path(path, args.on_wine)

    generated = args.out / "generated"
    generated.mkdir(exist_ok=True)
    # (UTF-8 with its mark: the compiler reads a script without one in the system's code page)
    listed = generated / "files.iss"
    listed.write_text("\n".join([*file_lines(build, place(files), place(build_list)), ""]), encoding="utf-8-sig")
    places = {
        "SourceFolder": place(HERE),
        "Pictures": place(HERE / "pictures"),
        "FileList": place(listed),
        "Helper": place(helper),
        "OutputFolder": place(args.out),
    }
    uninstaller = args.unsigned_uninstaller or args.signed_uninstaller
    if uninstaller:
        uninstaller.mkdir(parents=True, exist_ok=True)
        places["SignedUninstallerFolder"] = place(uninstaller)
        before = set(uninstaller.iterdir())
        if args.unsigned_uninstaller and before:
            raise Refused(f"{uninstaller} is not empty")
    main_script = generated / "setup.iss"
    main_script.write_text(script(build, places, args.pack), encoding="utf-8-sig")
    command = [*shlex.split(args.iscc), "/Qp", place(main_script)]
    done = subprocess.run(command, check=False)
    if args.unsigned_uninstaller:
        # (the compiler stops here by design: it has written the program and waits for its signature)
        made = sorted(set(uninstaller.iterdir()) - before)
        if len(made) != 1:
            raise Refused(f"the compiler wrote {[str(p) for p in made]} (exit code {done.returncode})")
        print(f"sign this file in place: {made[0]}")
        return 0
    if args.signed_uninstaller and set(uninstaller.iterdir()) != before:
        raise Refused(f"{uninstaller} holds no uninstaller of this version, build number and compiler")
    if done.returncode != 0:
        raise Refused(f"the compiler: exit code {done.returncode}")
    setup = args.out / f"{OUTPUT}.exe"
    with setup.open("rb") as opened:
        digest = hashlib.file_digest(opened, "sha256").hexdigest()
    print(f"{setup}: {setup.stat().st_size} bytes, sha256 {digest}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
