#!/usr/bin/env python3
"""Unit tests of build.py: `python3 -m unittest discover -s Engine/tools/installer`. No compiler and no Windows needed:
a small program stands in for Inno Setup (trial.py tries the Setup it makes)."""

import contextlib
import hashlib
import io
import json
import re
import shlex
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import build  # noqa: E402

PARTS = {
    "Project Avalanche.exe": "launcher",
    "app/avalanche-game.exe": "core",
    "app/fonts/fonts.toml": "core",
    "app/avalanche-server.exe": "server",
    "app/ssx-assets.exe": "tools",
}
# What the compiler does when a signed uninstaller is asked for: the file written, an error until it is signed.
COMPILER = """
import pathlib, re, sys
script = pathlib.Path(sys.argv[-1]).read_text(encoding="utf-8-sig")
value = dict(re.findall(r'#define (\\w+) "([^"]*)"', script))
folder = value.get("SignedUninstallerFolder")
if folder:
    program = pathlib.Path(folder, "uninst-" + value["Version"] + ".e64")
    if not program.exists() or program.read_text() != "signed":
        program.write_text("unsigned")
        sys.exit(2)
pathlib.Path(value["OutputFolder"], value["OutputName"] + ".exe").write_text("setup")
"""


class BuildTests(unittest.TestCase):
    def setUp(self) -> None:
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.dir = Path(scratch.name)
        self.given = self.dir / "in"
        for path in PARTS:
            file = self.given / path
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(path.encode())
        # (as avalanche-publish's finished.rs writes it: ssx-update's record.rs, every optional part wanted)
        marker = {"format": 1, "product": "project-avalanche", "platform": build.PLATFORM, "how": "portable"}
        (self.given / "install.json").write_text(json.dumps({**marker, "parts": {"server": True, "tools": True}}))
        (self.given / "update").mkdir()
        self.helper = self.dir / "avalanche-setup.exe"
        self.helper.write_bytes(b"helper")
        self.list = {
            "format": 1,
            "platform": build.PLATFORM,
            "version": "0.5.1-dev",
            "build": 216,
            "parts": [{"id": part, "required": part in ("launcher", "core")} for part in ("launcher", "core", "server", "tools")],
            "files": [
                {"path": path, "part": part, "size": len(path), "sha256": hashlib.sha256(path.encode()).hexdigest()}
                for path, part in PARTS.items()
            ],
        }
        (self.dir / "iscc.py").write_text(COMPILER)
        self.save()

    def save(self) -> None:
        (self.given / "update/installed.json").write_text(json.dumps(self.list))

    def make(self, *words: str) -> tuple[int, str]:
        said = io.StringIO()
        iscc = shlex.join([sys.executable, "-I", str(self.dir / "iscc.py")])
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
            code = build.main([str(self.given), "--helper", str(self.helper), "--out", str(self.dir / "out"), "--iscc", iscc, *words])
        return code, said.getvalue()

    def refused(self, *words: str) -> str:
        code, said = self.make(*words)
        self.assertEqual(code, 1, said)
        self.assertFalse((self.dir / "out" / f"{build.OUTPUT}.exe").exists())
        return said

    def test_setup_is_made(self) -> None:
        code, said = self.make()
        self.assertEqual(code, 0, said)
        self.assertIn(hashlib.sha256(b"setup").hexdigest(), said)
        script = (self.dir / "out/generated/setup.iss").read_text(encoding="utf-8-sig")
        value = dict(re.findall(r'#define (\w+) "([^"]*)"', script))
        self.assertEqual((value["Version"], value["FileVersion"]), ("0.5.1-dev", "0.5.1.216"))
        sizes = {part: sum(len(p) for p, of in PARTS.items() if of == part) for part in ("server", "tools")}
        self.assertEqual((int(value["ServerBytes"]), int(value["ToolsBytes"])), (sizes["server"], sizes["tools"]))
        self.assertEqual(int(value["GameBytes"]), sum(map(len, PARTS)) - sum(sizes.values()))
        self.assertEqual(int(value["LargestBytes"]), max(map(len, PARTS)))
        self.assertTrue(script.rstrip().endswith('project-avalanche.iss"'))

    def test_every_file_comes_by_its_hash_and_the_launcher_and_the_list_last(self) -> None:
        lines = build.file_lines(self.list, "Z:\\a {b}", "Z:\\a {b}\\update\\installed.json")
        self.assertEqual(len(lines), len(PARTS) + 1)
        self.assertIn('DestName: "installed.json"', lines[-1])
        self.assertIn('DestDir: "{app}\\update"', lines[-1])
        self.assertTrue(
            lines[-2].startswith(
                'Source: "Z:\\a {{b}\\Project Avalanche.exe"; DestDir: "{app}\\app"; '
                'DestName: "Project Avalanche.exe.setup"; AfterInstall: PlaceLauncher; Components: game;'
            )
        )
        for line in lines[:-1]:
            self.assertRegex(line, r'Hash: "[0-9a-f]{64}"')
        for line in lines:
            self.assertTrue(line.endswith("Flags: ignoreversion uninsneveruninstall"), line)
        fonts = next(line for line in lines if "fonts.toml" in line)
        self.assertIn('DestDir: "{app}\\app\\fonts"', fonts)
        self.assertIn("Components: server;", next(line for line in lines if "avalanche-server" in line))

    def test_files_that_are_not_the_lists(self) -> None:
        game = self.given / "app/avalanche-game.exe"
        was = game.read_bytes()
        game.write_bytes(b"x" * len(was))
        self.assertIn("not the file of the list", self.refused())
        game.unlink()
        self.assertIn("missing ['app/avalanche-game.exe']", self.refused())
        game.symlink_to(self.given / "app/ssx-assets.exe")
        self.assertIn("a link", self.refused())
        game.unlink()
        game.write_bytes(was)
        (self.given / "app/extra.dll").write_bytes(b"")
        self.assertIn("not in the list ['app/extra.dll']", self.refused())
        (self.given / "app/extra.dll").unlink()
        (self.given / "update/journal").write_bytes(b"")
        self.assertIn("not in the list ['update/journal']", self.refused())
        (self.given / "update/journal").unlink()
        self.helper.unlink()
        self.assertIn("is missing", self.refused())

    def test_the_folders_own_files_are_not_installed(self) -> None:
        (self.given / "recomplauncher.json").write_text("{}")
        code, said = self.make()
        self.assertEqual(code, 0, said)
        lines = (self.dir / "out/generated/files.iss").read_text(encoding="utf-8-sig")
        self.assertNotIn("recomplauncher.json", lines)
        self.assertNotIn("install.json", lines.replace("installed.json", ""))
        self.assertNotIn("avalanche-setup", lines)

    def test_folders_that_are_not_a_finished_one(self) -> None:
        marker = self.given / "install.json"
        whole = json.loads(marker.read_text())
        for change, said in (
            ({"platform": "linux-x64"}, "not windows-x64"),
            ({"product": "other"}, "not the marker"),
            ({"format": 2}, "not the marker"),
        ):
            with self.subTest(change=change):
                marker.write_text(json.dumps({**whole, **change}))
                self.assertIn(said, self.refused())
        marker.write_text("{")
        self.refused()
        marker.unlink()
        marker.symlink_to(self.dir / "iscc.py")
        self.assertIn("a link", self.refused())
        marker.unlink()
        self.refused()
        marker.write_text(json.dumps(whole))
        (self.given / "update/installed.json").unlink()
        self.refused()

    def test_lists_that_are_refused(self) -> None:
        whole = json.dumps(self.list)
        first = self.list["files"][0]
        for change in (
            {"format": 2},
            {"platform": "linux-x64"},
            {"version": '0.5.1"'},
            {"version": "0.5"},
            {"build": 0},
            {"build": 70000},
            {"build": "216"},
            {"parts": self.list["parts"][:3]},
            {"parts": [*self.list["parts"], {"id": "music", "required": False}]},
            {"files": self.list["files"][1:]},
            {"files": [*self.list["files"], first]},
            {"files": [*self.list["files"], {**first, "path": "project avalanche.EXE"}]},
            *(
                {"files": [*self.list["files"], {**first, "path": path}]}
                for path in ("app/../x", "/app/x", "app\\x", "install.json", "app/a/b/c/d", 'app/a"b', "app/a{b}", "app/x.", "app/")
            ),
            {"files": [{**first, "part": "other"}, *self.list["files"][1:]]},
            {"files": [{**first, "sha256": "0" * 63}, *self.list["files"][1:]]},
        ):
            with self.subTest(change=str(change)[:80]):
                self.list = {**json.loads(whole), **change}
                self.save()
                self.refused()

    def test_a_signed_uninstaller_in_two_steps(self) -> None:
        folder = self.dir / "uninstaller"
        code, said = self.make("--unsigned-uninstaller", str(folder))
        self.assertEqual(code, 0, said)
        (program,) = folder.iterdir()
        self.assertIn(str(program), said)
        self.assertFalse((self.dir / "out" / f"{build.OUTPUT}.exe").exists(), "no Setup before it is signed")
        self.assertIn("is not empty", self.refused("--unsigned-uninstaller", str(folder)))
        program.write_text("signed")
        code, said = self.make("--signed-uninstaller", str(folder))
        self.assertEqual(code, 0, said)

    def test_a_signed_uninstaller_of_another_version(self) -> None:
        folder = self.dir / "uninstaller"
        folder.mkdir()
        (folder / "uninst-0.5.0.e64").write_text("signed")
        self.assertIn("no uninstaller of this version", self.refused("--signed-uninstaller", str(folder)))

    def test_a_compiler_that_fails(self) -> None:
        (self.dir / "iscc.py").write_text("raise SystemExit(2)")
        self.assertIn("exit code 2", self.refused())

    def test_paths_for_a_compiler_in_wine(self) -> None:
        self.assertEqual(build.windows_path(Path("/a b/c"), True), "Z:\\a b\\c")


class TextTests(unittest.TestCase):
    """The two languages say the same things (crates/ssx-install has the test for the reasons and warnings)."""

    def messages(self, name: str) -> dict[str, str]:
        text = (HERE / f"{name}.isl").read_text(encoding="utf-8-sig")
        return dict(re.findall(r"^(\w+)=(.*)$", text, re.MULTILINE))

    def test_each_message_in_both_languages_with_the_same_places(self) -> None:
        english, german = self.messages("en"), self.messages("de")
        self.assertEqual(english.keys(), german.keys())
        for name, text in english.items():
            places = [sorted(set(re.findall(r"%[0-9n]|\[name(?:/ver)?\]", said))) for said in (text, german[name])]
            self.assertEqual(places[0], places[1], name)

    def test_each_message_the_scripts_ask_for_is_there(self) -> None:
        scripts = "".join((HERE / name).read_text(encoding="utf-8") for name in ("project-avalanche.iss", "folder.iss", "uninstall.iss"))
        asked = set(re.findall(r"CustomMessage\('(\w+)'\)|\{cm:(\w+)", scripts))
        asked = {first or second for first, second in asked}
        self.assertGreater(len(asked), 20)
        self.assertEqual(sorted(asked - self.messages("en").keys()), [])


if __name__ == "__main__":
    unittest.main()
