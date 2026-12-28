#!/usr/bin/env python3
"""Tries a finished Setup for Windows: installs, repairs, refusals, cuts and removals, with a player's files around them.

    trial.py SETUP FOLDER --helper avalanche-setup.exe --drive-c DIR [--run COMMAND] [NAME…]

SETUP is build.py's result, FOLDER the finished folder and `--helper` the program it was made from. `--drive-c` is where this system sees drive C:, and
`--run` what starts a Windows program: Wine with a prefix made for this alone, or nothing on Windows itself. Every trial
works in C:\\Trial and in the player's folder of this user; on a PC that has Project Avalanche or a player's files
already, nothing is tried. Each trial photographs the whole of C:\\Trial and the player's folder (every file's hash, every
link as a link) and names what may differ afterwards: anything else is a failure.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import time
from collections.abc import Callable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build as builder  # noqa: E402

KEY = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{BC088E2C-8A58-44C6-8DE1-2B556609C9E0}_is1"
DEFAULT = "(Default)"
LINK_KEY = r"HKCU\Software\Classes\avalanche"
TRIAL = r"C:\Trial"
QUIET = ("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART")
# Inno Setup's exit code for "Setup was not able to proceed" (PrepareToInstall said no).
REFUSED = 7
# How long Setup and the uninstaller wait for a program of the folder (folder.iss, uninstall.iss), seconds.
PATIENCE = 60

UNPACKED = ("big/cache1/data/xenon/a.vlt", "big/data0/data/b.bin", "disc/data/common/fmv/alps.vp6")

Tree = dict[str, str]


class Failed(AssertionError):
    """A trial found something else than it expects."""


class Pc:
    """The Windows PC, seen from here."""

    def __init__(self, setup: Path, given: Path, helper: Path, drive_c: Path, command: list[str]) -> None:
        self.setup, self.helper, self.drive_c, self.command = setup, helper, drive_c, command
        self.old_package: Path | None = None
        self.build = builder.read_list(given / builder.BUILD_LIST)
        self.list_bytes = (given / builder.BUILD_LIST).read_bytes()
        self.player = self.folder("LOCALAPPDATA") + r"\Project Avalanche"
        self.programs = self.folder("APPDATA") + r"\Microsoft\Windows\Start Menu\Programs"
        self.system = self.folder("SystemRoot") + r"\system32"

    def folder(self, name: str) -> str:
        """A folder that a variable names there. (A Wine that is just starting may say nothing once.)"""
        for _ in range(3):
            said = self.text(["cmd", "/c", f"echo %{name}%"]).strip()
            if said.upper().startswith("C:\\"):
                return said
        raise SystemExit(f"%{name}% is {said!r}")

    def here(self, path: str) -> Path:
        """A path of drive C: as this system opens it."""
        if not path.upper().startswith("C:\\"):
            raise Failed(f"{path!r} is not on C:")
        return self.drive_c.joinpath(*path[3:].split("\\"))

    def start(self, words: list[str], **more: object) -> subprocess.Popen:
        return subprocess.Popen([*self.command, *words], **more)

    def run(self, words: list[str], timeout: float = 240) -> int:
        """A program's exit code. (Its output is not read: what it starts would hold the pipe open.)"""
        quiet = {"stdin": subprocess.DEVNULL, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
        return subprocess.run([*self.command, *words], timeout=timeout, check=False, **quiet).returncode

    def text(self, words: list[str]) -> str:
        done = subprocess.run([*self.command, *words], timeout=60, check=False, capture_output=True)
        return done.stdout.decode("utf-8", "replace")

    def install(self, folder: str, *words: str) -> int:
        """Setup, silently; its log stays in C:\\Trial.log."""
        return self.run([str(self.setup), *QUIET, r"/LOG=C:\Trial.log", f"/DIR={folder}", *words])

    def uninstall(self, folder: str, *words: str) -> int:
        """The uninstaller, silently, until it has ended (the program in the folder hands over to a copy of itself)."""
        code = self.run([folder + r"\unins000.exe", *QUIET, r"/LOG=C:\Trial.log", *words])
        for _ in range(100):
            if "_unins.tmp" not in self.text(["tasklist"]).lower():
                break
            time.sleep(0.2)
        return code

    def unpack(self, folder: str) -> None:
        """Game data as the launcher's setup of them leaves them (two archives' files and a movie)."""
        rows = []
        for path in UNPACKED:
            self.write(folder + "\\" + path.replace("/", "\\"), path)
            rows.append(f"{path}\t{len(path)}\t{'0' * 64}\n")
        self.write(folder + r"\content.tsv", "path\tsize\tblake3\n" + "".join(rows))
        self.write(folder + r"\setup.json", json.dumps({"format": 2, "complete": True, "finished": {}}))
        self.write(folder + r"\setup.lock", "")

    def kill(self, *names: str) -> None:
        """The programs of these names ended, and those they were about to start."""
        while any(name[:25].lower() in self.text(["tasklist"]).lower() for name in names):
            for name in names:
                self.run(["taskkill", "/F", "/IM", name])

    def value(self, name: str, key: str = KEY) -> str | None:
        """A text or number of the registry, exactly: `reg query` prints in the console's code page, which loses letters
        such as those of "Übung 雪"; `reg export` writes UTF-16."""
        out = self.here(r"C:\Value.reg")
        out.unlink(missing_ok=True)
        self.run(["reg", "export", key, r"C:\Value.reg", "/y"])
        if not out.is_file():
            return None
        text = out.read_bytes().decode("utf-16")
        out.unlink()
        section = "[" + key.replace("HKCU\\", "HKEY_CURRENT_USER\\", 1) + "]"
        head = "@=" if name == DEFAULT else json.dumps(name) + "="
        inside = False
        for line in text.splitlines():
            if line.startswith("["):
                inside = line.lower() == section.lower()
            elif inside and line.startswith(head):
                said = line[len(head) :]
                if said.startswith("dword:"):
                    return str(int(said[6:], 16))
                return json.loads(said) if said.startswith('"') else said
        return None

    def link(self, at: str, to: str) -> None:
        """A junction, which every user may make."""
        self.run(["cmd", "/c", "mklink", "/J", at, to])
        if "JUNCTION" not in self.text(["cmd", "/c", "dir", "/a", at.rpartition("\\")[0]]):
            raise Failed(f"no junction {at}")

    def write(self, path: str, text: str) -> None:
        file = self.here(path)
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, encoding="utf-8")

    def tree(self, root: str) -> Tree:
        """Everything below a folder: a file by its hash, a folder as "folder", a link by what it is here."""
        top, found = self.here(root), {}
        if not top.is_dir():
            return found
        for folder, folders, files in os.walk(top):
            for name in folders:
                found[str(Path(folder, name).relative_to(self.drive_c))] = "folder"
            for name in files:
                path = Path(folder, name)
                found[str(path.relative_to(self.drive_c))] = (
                    "link" if path.is_symlink() else hashlib.sha256(path.read_bytes()).hexdigest()
                )
        return {path.replace("/", "\\"): what for path, what in found.items()}

    def all(self) -> Tree:
        return {**self.tree(TRIAL), **self.tree(self.player)}

    def wipe(self) -> None:
        """Back to a PC without Project Avalanche."""
        for folder in (TRIAL, self.player):
            # (a program of the trial before may still be ending)
            for _ in range(20):
                self.run(["cmd", "/c", "rmdir", "/s", "/q", folder])
                if not self.here(folder).exists():
                    break
                time.sleep(1)
            else:
                raise SystemExit(f"{folder} could not be cleared")
        self.here(self.programs + r"\Project Avalanche.lnk").unlink(missing_ok=True)
        for key in (KEY, LINK_KEY):
            self.run(["reg", "delete", key, "/f"])
        self.here(TRIAL).mkdir()

    def is_fresh(self) -> bool:
        return self.value("DisplayName") is None and not self.here(self.player).exists() and not self.here(TRIAL).exists()


def expect(what: str, found: object, wanted: object) -> None:
    if found != wanted:
        raise Failed(f"{what}: {found!r}, not {wanted!r}")


def below(tree: Tree, folder: str) -> Tree:
    start = folder[3:] + "\\"
    return {path[len(start) :]: what for path, what in tree.items() if path.startswith(start)}


def untouched(before: Tree, after: Tree, ours: tuple[str, ...]) -> None:
    """Nothing differs but below or at the paths `ours`."""
    mine = tuple(path[3:].lower() for path in ours)
    for path in sorted(before.keys() | after.keys()):
        low = path.lower()
        if before.get(path) != after.get(path) and not any(low == m or low.startswith(m + "\\") for m in mine):
            raise Failed(f"{path}: {before.get(path)} before, {after.get(path)} after")


def ours_in(folder: str) -> tuple[str, ...]:
    """What Setup may write or delete in an install folder."""
    names = ("app", "update", "Project Avalanche.exe", "install.json", "unins000.exe", "unins000.dat", "unins000.msg")
    return tuple(f"{folder}\\{name}" for name in names)


def is_whole(pc: Pc, folder: str, parts: tuple[str, ...] = (), how: str = "setup") -> None:
    """The install is what the list says with these optional parts, no file more or less."""
    tree = below(pc.tree(folder), folder)
    files = [file for file in pc.build["files"] if file["part"] not in builder.PARTS or file["part"] in parts]
    wanted = {file["path"].replace("/", "\\"): file["sha256"] for file in files}
    found = {path: what for path, what in tree.items() if path.startswith("app\\") and what != "folder"}
    found[builder.LAUNCHER] = tree.get(builder.LAUNCHER, "missing")
    expect("the files", found, wanted)
    updates = {path for path in tree if path.startswith("update\\")}
    expect("update", updates, {"update\\lock", "update\\installed.json"})
    expect("installed.json", pc.here(folder + r"\update\installed.json").read_bytes() == pc.list_bytes, True)
    marker = json.loads(pc.here(folder + r"\install.json").read_bytes())
    expect("how", marker["how"], how)
    expect("the parts", marker["parts"], {part: part in parts for part in builder.PARTS})
    expect("the uninstaller", "unins000.exe" in tree, how == "setup")


TRIALS: dict[str, Callable[[Pc], None]] = {}


def trial(work: Callable[[Pc], None]) -> Callable[[Pc], None]:
    TRIALS[work.__name__.replace("_", "-")] = work
    return work


def player_files(pc: Pc) -> None:
    """A player's folder as 0.4.x leaves it."""
    for name, text in {
        "settings.json": "{}",
        "identity.key": "a key",
        r"Profiles\one\save.bin": "a save",
        r"Mods\snow\mod.toml": "a mod",
        r"Screenshots\1.png": "a picture",
    }.items():
        pc.write(f"{pc.player}\\{name}", text)


@trial
def a_new_install(pc: Pc) -> None:
    """Into a folder with spaces and other letters; the player's files and the folder beside it stay."""
    player_files(pc)
    pc.write(TRIAL + r"\Games\Other Game\save.dat", "theirs")
    folder = TRIAL + "\\Games\\Übung 雪"
    before = pc.all()
    expect("exit code", pc.install(folder), 0)
    is_whole(pc, folder)
    untouched(before, pc.all(), (folder,))
    expect("the start menu", pc.here(pc.programs + r"\Project Avalanche.lnk").is_file(), True)
    expect("the list of apps", pc.value("DisplayVersion"), pc.build["version"])
    expect("links", folder in (pc.value(DEFAULT, LINK_KEY + r"\shell\open\command") or ""), True)


@trial
def links_the_player_does_not_want(pc: Pc) -> None:
    """Unticked, the links stay off and the choice is kept: installing again without a word does not turn them on."""
    folder = TRIAL + r"\Games\PA"
    player_files(pc)
    expect("exit code", pc.install(folder, "/MERGETASKS=!links"), 0)
    expect("links", pc.value("URL Protocol", LINK_KEY), None)
    expect("the choice", json.loads(pc.here(pc.player + r"\settings.json").read_bytes()).get("game_links"), False)
    expect("exit code", pc.install(folder), 0)
    expect("links", pc.value("URL Protocol", LINK_KEY), None)


@trial
def links_of_another_program(pc: Pc) -> None:
    """Another program's links stay its own, though ours are ticked."""
    command = r'"C:\Other\other.exe" "%1"'
    pc.run(["reg", "add", LINK_KEY + r"\shell\open\command", "/ve", "/d", command, "/f"])
    expect("exit code", pc.install(TRIAL + r"\Games\PA"), 0)
    expect("links", pc.value(DEFAULT, LINK_KEY + r"\shell\open\command"), command)


@trial
def a_folder_with_other_files(pc: Pc) -> None:
    """The install gets a folder of its own in it."""
    pc.write(TRIAL + r"\Games\Other Game\save.dat", "theirs")
    before = pc.all()
    expect("exit code", pc.install(TRIAL + r"\Games"), 0)
    folder = TRIAL + r"\Games\Project Avalanche"
    is_whole(pc, folder)
    untouched(before, pc.all(), (folder,))


@trial
def a_repair(pc: Pc) -> None:
    """Over an install whose later version had other files, was cut in an update and has a link in app: the player's files
    beside, above and inside stay, and so does what the link leads to."""
    folder = TRIAL + r"\Games\PA"
    expect("exit code", pc.install(folder, "/COMPONENTS=game,server"), 0)
    player_files(pc)
    for name in ("notes.txt", r"GameData\big\data0\x.bin", r"GameData\setup.json", r"Screenshots\1.png", r"apps\mine.txt"):
        pc.write(f"{folder}\\{name}", f"the player's {name}")
    pc.write(TRIAL + r"\Games\save.dat", "theirs")
    pc.write(TRIAL + r"\Outside\precious.txt", "theirs")
    for name in (r"app\avalanche-game.exe", r"app\later\deep\new.bin", r"app\extra.dll", r"update\journal", r"update\work\1"):
        pc.write(f"{folder}\\{name}", "of a later version")
    pc.link(folder + r"\app\link", TRIAL + r"\Outside")
    pc.link(folder + r"\update\link", TRIAL + r"\Outside")
    marker = json.loads(pc.here(folder + r"\install.json").read_bytes())
    pc.write(folder + r"\install.json", json.dumps({**marker, "later": 1}))
    before = pc.all()
    expect("exit code", pc.install(folder), 0)
    is_whole(pc, folder, ("server",))
    untouched(before, pc.all(), ours_in(folder))
    expect("a later version's word", json.loads(pc.here(folder + r"\install.json").read_bytes())["later"], 1)


@trial
def other_parts(pc: Pc) -> None:
    """Setup run again with other parts takes the old ones away."""
    folder = TRIAL + r"\PA"
    expect("exit code", pc.install(folder, "/COMPONENTS=game,server"), 0)
    is_whole(pc, folder, ("server",))
    expect("exit code", pc.install(folder, "/COMPONENTS=game,tools"), 0)
    is_whole(pc, folder, ("tools",))


@trial
def a_folder_of_0_4(pc: Pc) -> None:
    """0.4.x: everything beside the launcher. Our files go, the player's stay."""
    folder = TRIAL + r"\Games\ssx"
    old = ("Project Avalanche.exe", "avalanche-game.exe", "avalanche-movie.exe", "README.txt", r"fonts\fonts.toml")
    for name in old:
        pc.write(f"{folder}\\{name}", "0.4.4")
    for name in (r"fonts\my own.ttf", "notes.txt", r"recordings\1.mkv"):
        pc.write(f"{folder}\\{name}", "the player's")
    player_files(pc)
    before = pc.all()
    expect("exit code", pc.install(folder), 0)
    is_whole(pc, folder)
    after = pc.all()
    untouched(before, after, (*ours_in(folder), *(f"{folder}\\{name}" for name in old)))
    expect("old files", [name for name in old[1:] if name in below(after, folder)], [])


@trial
def a_portable_folder(pc: Pc) -> None:
    """Repaired, and neither registered nor given an uninstaller."""
    folder = TRIAL + r"\PA"
    marker = {"format": 1, "product": "project-avalanche", "platform": "windows-x64", "how": "portable"}
    pc.write(folder + r"\install.json", json.dumps({**marker, "parts": {"server": False, "tools": True}}))
    pc.write(folder + r"\Project Avalanche.exe", "damaged")
    pc.write(folder + r"\app\avalanche-game.exe", "damaged")
    pc.write(folder + r"\portable.txt", "")
    pc.write(folder + r"\PortableData\profiles\one\save.bin", "a save")
    before = pc.all()
    expect("exit code", pc.install(folder), 0)
    is_whole(pc, folder, ("tools",), "portable")
    untouched(before, pc.all(), ours_in(folder))
    expect("the list of apps", pc.value("DisplayName"), None)
    expect("the start menu", pc.here(pc.programs + r"\Project Avalanche.lnk").exists(), False)


@trial
def refused_folders(pc: Pc) -> None:
    """Nothing is written where Setup says no, and none is asked about in silence."""
    player_files(pc)
    pc.write(TRIAL + r"\file.txt", "a file")
    pc.write(TRIAL + r"\recomp\recompdata\x", "RecompLauncher's")
    pc.write(TRIAL + r"\newer\install.json", '{"format": 9, "product": "project-avalanche"}')
    before = pc.all()
    for folder in (
        "C:\\",
        r"C:\Program Files\Project Avalanche",
        r"C:\Windows\Project Avalanche",
        pc.player,
        pc.player + r"\PA",
        TRIAL + r"\file.txt",
        TRIAL + r"\newer",
        TRIAL + "\\" + "long-name-" * 12 + "\\" + "x" * 60,
    ):
        expect(f"exit code for {folder}", pc.install(folder), REFUSED)
        untouched(before, pc.all(), ())
    expect("the list of apps", pc.value("DisplayName"), None)


@trial
def a_running_program(pc: Pc) -> None:
    """Asked to end, never ended by Setup: it waits, and then leaves everything as it is."""
    folder = TRIAL + r"\PA"
    expect("exit code", pc.install(folder), 0)
    game = pc.here(folder + r"\app\avalanche-game.exe")
    game.write_bytes(pc.here(pc.system + r"\cmd.exe").read_bytes())
    before = pc.all()
    running = pc.start([folder + r"\app\avalanche-game.exe", "/q"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
    time.sleep(3)
    began = time.monotonic()
    expect("exit code", pc.install(folder), REFUSED)
    expect("it waited", time.monotonic() - began >= PATIENCE, True)
    untouched(before, pc.all(), ())
    expect("the program", running.poll(), None)
    again = pc.start([str(pc.setup), *QUIET, f"/DIR={folder}"])
    time.sleep(5)
    running.communicate(b"exit\r\n", timeout=30)
    expect("exit code once it has ended", again.wait(timeout=120), 0)
    is_whole(pc, folder)


@trial
def cut_anywhere(pc: Pc) -> None:
    """Setup killed at many moments of a repair: the next one makes the install whole and takes away the temporary
    files Inno Setup left at the root, the player's files stay."""
    folder = TRIAL + r"\PA"
    expect("exit code", pc.install(folder, "/COMPONENTS=game,tools"), 0)
    pc.write(folder + r"\notes.txt", "the player's")
    pc.write(folder + r"\GameData\setup.json", "the player's")
    before = pc.all()
    began = time.monotonic()
    expect("exit code", pc.install(folder), 0)
    lasts = time.monotonic() - began
    cut, seen = 0, set()
    for step in range(12):
        job = pc.start([str(pc.setup), *QUIET, f"/DIR={folder}"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(lasts * (step + 1) / 13)
        pc.kill(pc.setup.stem + ".tmp", "avalanche-setup.exe", pc.setup.name)
        cut += job.wait(timeout=60) != 0
        # (a trial of the folder that was cut leaves its file; the next Setup takes it away)
        after = {path: what for path, what in pc.all().items() if not path.startswith(r"Trial\PA\.avalanche-trial-")}
        left = inno_leftovers(pc, folder)
        uninstaller = pc.here(folder + r"\unins000.exe")
        whose = uninstaller.read_bytes() if uninstaller.is_file() else None
        seen.update((path, whose is not None and whose.startswith(pc.here(path).read_bytes())) for path in left)
        untouched(before, after, (*ours_in(folder), folder + r"\install.json.partial", *left))
    expect("exit code", pc.install(folder), 0)
    is_whole(pc, folder, ("tools",))
    expect("Inno's copies at the root after a whole Setup", inno_leftovers(pc, folder), ())
    untouched(before, pc.all(), ours_in(folder))
    names = ", ".join(sorted(path.rpartition("\\")[2] + (" (uninstaller)" if begins else "") for path, begins in seen))
    print(f"    killed {cut} of 12 times before the end; Inno's temporary files at the root after a cut: {len(seen)}"
          f"{f' ({names})' if names else ''}; after the next whole Setup: 0")


def inno_leftovers(pc: Pc, folder: str) -> tuple[str, ...]:
    """What Inno Setup leaves at the root when it is killed while it puts a file there (it writes every file through
    is-<ten of 0-9 A-Z>.tmp beside its place, the uninstaller's too): plain files of exactly that name. Setup's prepare
    step and the uninstaller remove them; the player's files in these trials have other names."""
    found = []
    for path in pc.here(folder).iterdir():
        if re.fullmatch(r"is-[0-9A-Z]{10}\.tmp", path.name) and path.is_file() and not path.is_symlink():
            found.append(f"{folder}\\{path.name}")
    return tuple(found)


@trial
def inno_s_leftovers(pc: Pc) -> None:
    """Inno Setup's temporary copies at the root of an install go at the next Setup and at an uninstall, by their
    exact name; a folder or a junction of that name, a name only like it and the same name below the root stay."""
    folder = TRIAL + r"\Spiele\PA"
    expect("exit code", pc.install(folder), 0)
    exact = ("is-0123456789.tmp", "is-ABCDEFGHIJ.tmp")
    # (none the same as another but for the case: Windows keeps one file for all spellings of a name)
    alike = ("is-abcdefghjk.tmp", "is-ABCDEFGHIJK.tmp", "IS-ZXCVBNMASD.tmp", "is-POIUYTREWQ.TMP", "is-ABCDEFGHI_.tmp",
             "is-ABCDEFGHIJ.tmp.x")

    def plant() -> None:
        for name in exact:
            pc.write(f"{folder}\\{name}", "a partial uninstaller")
        for name in alike:
            pc.write(f"{folder}\\{name}", "the player's")
        pc.write(folder + r"\is-F0LDER0000.tmp\inside.txt", "the player's")
        pc.write(folder + r"\GameData\is-ABCDEFGHIJ.tmp", "the player's")
        pc.write(TRIAL + r"\Outside\is-ABCDEFGHIJ.tmp", "the player's")
        if not pc.here(folder + r"\is-L1NK000000.tmp").exists():
            pc.link(folder + r"\is-L1NK000000.tmp", TRIAL + r"\Outside")

    plant()
    before = pc.all()
    expect("exit code", pc.install(folder), 0)
    is_whole(pc, folder)
    untouched(before, pc.all(), (*ours_in(folder), *(f"{folder}\\{name}" for name in exact)))
    for name in exact:
        expect(name, pc.here(f"{folder}\\{name}").exists(), False)
    plant()
    before = pc.all()
    expect("exit code", pc.uninstall(folder), 0)
    # (the junction, the folder and every name only like Inno's stay: gone() allows nothing else to change)
    gone(before, pc.all(), (*ours_in(folder), *(f"{folder}\\{name}" for name in exact)))


def gone(before: Tree, after: Tree, ours: tuple[str, ...]) -> None:
    """All of `ours` is gone, and nothing else (a folder that had nothing but ours in it is ours too)."""
    untouched(before, after, ours)
    mine = [path[3:].lower() for path in ours]
    left = [path for path in after if any(path.lower() == m or path.lower().startswith(m + "\\") for m in mine)]
    expect("left of ours", left, [])


def is_off_the_system(pc: Pc) -> None:
    expect("the list of apps", pc.value("DisplayName"), None)
    expect("the start menu", pc.here(pc.programs + r"\Project Avalanche.lnk").exists(), False)


def updated(pc: Pc, folder: str) -> None:
    """The install as later versions leave it: files Setup never heard of."""
    for name in (r"app\later\deep\new.bin", r"app\extra.dll", r"update\kept\9\app\avalanche-game.exe", r"update\state.json"):
        pc.write(f"{folder}\\{name}", "of a later version")


@trial
def an_uninstall(pc: Pc) -> None:
    """After updates, with files of the player's in the folder and links in ours: the fixed names go, nothing else."""
    folder = TRIAL + r"\Games\Übung 雪"
    expect("exit code", pc.install(folder, "/COMPONENTS=game,tools", "/TASKS=links"), 0)
    expect("links", folder in (pc.value(DEFAULT, LINK_KEY + r"\shell\open\command") or ""), True)
    player_files(pc)
    updated(pc, folder)
    pc.unpack(folder + r"\GameData")
    pc.write(pc.player + r"\settings.json", json.dumps({"game_data": folder + r"\GameData"}))
    for name in ("notes.txt", r"apps\mine.txt", r"GameData\mine.txt", "Project Avalanche.exe.bak"):
        pc.write(f"{folder}\\{name}", "the player's")
    pc.write(TRIAL + r"\Games\save.dat", "theirs")
    pc.write(TRIAL + r"\Outside\precious.txt", "theirs")
    for at in (r"app\link", r"app\later\link", r"update\link"):
        pc.link(f"{folder}\\{at}", TRIAL + r"\Outside")
    before = pc.all()
    expect("exit code", pc.uninstall(folder), 0)
    gone(before, pc.all(), ours_in(folder))
    is_off_the_system(pc)
    expect("links", pc.value("URL Protocol", LINK_KEY), None)


@trial
def an_uninstall_that_leaves_nothing(pc: Pc) -> None:
    """The install folder goes when nothing else is in it, and the one above never does."""
    pc.here(TRIAL + r"\Games").mkdir()
    before = pc.all()
    folder = TRIAL + r"\Games\PA"
    expect("exit code", pc.install(folder), 0)
    updated(pc, folder)
    expect("exit code", pc.uninstall(folder), 0)
    untouched(before, pc.all(), ())
    is_off_the_system(pc)


@trial
def an_uninstall_with_everything_ticked(pc: Pc) -> None:
    """Game data in the install folder, then in another: what the launcher's lists name goes, the player's files stay."""
    for data in (TRIAL + r"\Games\PA\GameData", TRIAL + r"\Big drive\SSX data"):
        pc.wipe()
        folder = TRIAL + r"\Games\PA"
        expect("exit code", pc.install(folder), 0)
        player_files(pc)
        pc.unpack(data)
        pc.write(pc.player + r"\settings.json", json.dumps({"game_data": data}))
        pc.write(data + r"\big\data0\mine.txt", "the player's")
        pc.write(folder + r"\notes.txt", "the player's")
        pc.write(pc.player + r"\notes.txt", "the player's")
        before = pc.all()
        expect("exit code", pc.uninstall(folder, "/DELETEGAMEDATA", "/DELETEPLAYERFILES"), 0)
        lists = tuple(f"{data}\\{name}" for name in ("content.tsv", "setup.json", "setup.lock", r"big\cache1", r"big\data0\data", "disc"))
        saves = tuple(f"{pc.player}\\{name}" for name in ("settings.json", "identity.key", "Profiles", "Mods"))
        gone(before, pc.all(), (*ours_in(folder), *lists, *saves))


@trial
def an_uninstall_with_a_dead_launcher(pc: Pc) -> None:
    """The launcher does not start: the program goes, every file of the player's stays, ticked or not."""
    for launcher in (b"", b"not a program", None):
        pc.wipe()
        folder = TRIAL + r"\PA"
        expect("exit code", pc.install(folder), 0)
        player_files(pc)
        pc.unpack(folder + r"\GameData")
        pc.write(pc.player + r"\settings.json", json.dumps({"game_data": folder + r"\GameData"}))
        at = pc.here(folder + r"\Project Avalanche.exe")
        at.unlink() if launcher is None else at.write_bytes(launcher)
        before = pc.all()
        expect("exit code", pc.uninstall(folder, "/DELETEGAMEDATA", "/DELETEPLAYERFILES"), 0)
        gone(before, pc.all(), ours_in(folder))


@trial
def an_uninstall_where_ours_are_links(pc: Pc) -> None:
    """app and update are links that lead out: the links go, what they lead to stays."""
    folder = TRIAL + r"\PA"
    expect("exit code", pc.install(folder), 0)
    pc.write(TRIAL + r"\Outside\precious.txt", "theirs")
    for name in ("app", "update"):
        pc.run(["cmd", "/c", "rmdir", "/s", "/q", f"{folder}\\{name}"])
        pc.link(f"{folder}\\{name}", TRIAL + r"\Outside")
    before = pc.all()
    expect("exit code", pc.uninstall(folder), 0)
    untouched(before, pc.all(), (folder,))
    expect("the folder", pc.here(folder).exists(), False)


@trial
def an_uninstall_in_somebody_elses_folder(pc: Pc) -> None:
    """The install was deleted by hand and something else lies there: nothing of it is deleted."""
    folder = TRIAL + r"\PA"
    expect("exit code", pc.install(folder), 0)
    for name in ("app", "update"):
        pc.run(["cmd", "/c", "rmdir", "/s", "/q", f"{folder}\\{name}"])
    pc.here(folder + r"\Project Avalanche.exe").unlink()
    pc.write(folder + r"\install.json", '{"product": "another"}')
    pc.write(folder + r"\app\avalanche-game.exe", "theirs")
    pc.write(folder + r"\update\a", "theirs")
    before = pc.all()
    expect("exit code", pc.uninstall(folder), 0)
    gone(before, pc.all(), (folder + r"\unins000.exe", folder + r"\unins000.dat", folder + r"\unins000.msg"))
    is_off_the_system(pc)


@trial
def an_uninstall_while_the_game_runs(pc: Pc) -> None:
    """Nothing is deleted under a running program, and the program is not ended."""
    folder = TRIAL + r"\PA"
    expect("exit code", pc.install(folder), 0)
    game = pc.here(folder + r"\app\avalanche-game.exe")
    game.write_bytes(pc.here(pc.system + r"\cmd.exe").read_bytes())
    before = pc.all()
    running = pc.start([folder + r"\app\avalanche-game.exe", "/q"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
    time.sleep(3)
    expect("it says no", pc.uninstall(folder) != 0, True)
    untouched(before, pc.all(), ())
    expect("the program", running.poll(), None)
    running.communicate(b"exit\r\n", timeout=30)
    expect("exit code once it has ended", pc.uninstall(folder), 0)
    expect("the folder", pc.here(folder).exists(), False)


@trial
def a_folder_that_came_by_the_updater_of_0_4(pc: Pc) -> None:
    """The real 0.4.4 package's folder, as its updater leaves it, found by the note of the launcher and given to Setup
    silently, as the launcher's question does (section 8 row 4): an install of ours comes out, the old files go, the
    player's stay, and so does RecompLauncher's own file."""
    if pc.old_package is None:
        raise Failed("--old-package is not given")
    folder = TRIAL + r"\Games\Project Avalanche"
    shutil.copytree(pc.old_package, pc.here(folder))
    old = sorted(str(p.relative_to(pc.old_package)).replace("/", "\\") for p in pc.old_package.rglob("*") if p.is_file())
    for name in (r"fonts\my own.ttf", "notes.txt"):
        pc.write(f"{folder}\\{name}", "the player's")
    player_files(pc)
    pc.unpack(pc.player + r"\GameData")
    pc.write(pc.player + r"\installed-at.json", json.dumps({"format": 1, "folder": folder}))
    found = [line[7:] for line in pc.text([str(pc.helper), "find"]).splitlines() if line.startswith("folder=")]
    expect("found by the note", found[:1], [folder])
    before = pc.all()
    expect("exit code", pc.install(folder), 0)
    # (the parts as the folder has them: 0.4.4 had the server and the mod tools)
    is_whole(pc, folder, ("server", "tools"))
    after = pc.all()
    kept = "recomplauncher.json"
    untouched(before, after, (*ours_in(folder), *(f"{folder}\\{name}" for name in old if name != kept)))
    left = below(after, folder)
    expect("old files", [name for name in old if name in left and name not in (builder.LAUNCHER, kept)], [])
    expect("RecompLauncher's file", left.get(kept), below(before, folder).get(kept))
    expect("the list of apps", (pc.value("InstallLocation") or "").rstrip("\\"), folder)
    expect("the start menu", pc.here(pc.programs + r"\Project Avalanche.lnk").is_file(), True)


@trial
def a_move_to_another_folder(pc: Pc) -> None:
    """The launcher's "Move to another folder" for the real 0.4.4 folder: Setup installs into the new folder and then
    clears the old one by its names (/LEAVE); the player's files there stay, and so does RecompLauncher's own file."""
    if pc.old_package is None:
        raise Failed("--old-package is not given")
    old = TRIAL + r"\Games\Project Avalanche"
    shutil.copytree(pc.old_package, pc.here(old))
    names = sorted(str(p.relative_to(pc.old_package)).replace("/", "\\") for p in pc.old_package.rglob("*") if p.is_file())
    for name in (r"fonts\my own.ttf", "notes.txt"):
        pc.write(f"{old}\\{name}", "the player's")
    player_files(pc)
    new = TRIAL + r"\Programs\Project Avalanche"
    before = pc.all()
    expect("exit code", pc.install(new, f"/LEAVE={old}"), 0)
    is_whole(pc, new)
    kept = "recomplauncher.json"
    after = pc.all()
    untouched(before, after, (*ours_in(new), TRIAL + r"\Programs", *(f"{old}\\{name}" for name in names if name != kept)))
    left = sorted(below(after, old))
    expect("the old folder", left, ["fonts", r"fonts\my own.ttf", "notes.txt", kept])
    # a folder that holds no install of ours is not cleared
    pc.write(TRIAL + r"\Other\Project Avalanche.exe", "theirs")
    before = pc.all()
    expect("exit code", pc.install(new, f"/LEAVE={TRIAL}\\Other"), 0)
    untouched(before, pc.all(), ours_in(new))


def main(words: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("setup", type=Path)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--helper", type=Path, required=True)
    parser.add_argument("--drive-c", type=Path, required=True)
    parser.add_argument("--run", default="")
    parser.add_argument("--made-for-this", action="store_true", help="delete what an earlier trial left on this PC")
    parser.add_argument("--old-package", type=Path, help="the unpacked Windows package of 0.4.4, for its trial")
    parser.add_argument("names", nargs="*", metavar="NAME", help=f"of {', '.join(TRIALS)}")
    args = parser.parse_args(words)
    pc = Pc(args.setup.resolve(), args.folder, args.helper.resolve(), args.drive_c.resolve(), shlex.split(args.run))
    pc.old_package = args.old_package
    if not args.made_for_this and not pc.is_fresh():
        print("this PC has Project Avalanche, a player's files or C:\\Trial: nothing is tried here", file=sys.stderr)
        return 2
    failed = 0
    for name in args.names or TRIALS:
        pc.wipe()
        began = time.monotonic()
        try:
            TRIALS[name](pc)
            print(f"ok      {name} ({time.monotonic() - began:.0f} s)", flush=True)
        except (Failed, OSError, ValueError, KeyError, subprocess.TimeoutExpired) as why:
            failed += 1
            print(f"FAILED  {name}: {why}", flush=True)
            kept = pc.here(r"C:\Trial.log")
            if kept.exists():
                kept.rename(kept.with_name(f"Trial-{name}.log"))
    pc.wipe()
    pc.here(TRIAL).rmdir()
    pc.here(r"C:\Trial.log").unlink(missing_ok=True)
    print(f"{len(args.names or TRIALS) - failed} passed, {failed} failed")
    return int(failed > 0)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
