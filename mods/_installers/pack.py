"""Puts a mod's download together: pack.py on-foot "On-foot" 1.0.0 <avalanche-game.exe>

Makes mods-dist/<Title> v<version>/ and mods-dist/<Title>-v<version>.zip from mods/<name>, mods/_installers/<name>, the
game file and Project Avalanche's licences."""
import shutil
import sys
import zipfile
from pathlib import Path

name, title, version, game = sys.argv[1:5]
root = Path(__file__).resolve().parents[2]
out = root / "mods-dist" / f"{title} v{version}"
if out.exists():
    sys.exit(f"{out} is there already: move it away first")


def text(src: Path, dst: Path, newline: str):
    """(git may have changed the line ends: a shell script with Windows ones doesn't run)"""
    dst.parent.mkdir(parents=True, exist_ok=True)
    lines = src.read_text("utf-8").replace("\r\n", "\n")
    dst.write_text(lines, "utf-8", newline=newline)


installers = root / "mods" / "_installers" / name
for f in installers.rglob("*"):
    if f.is_file():
        text(f, out / f.relative_to(installers), "\n" if f.suffix == ".sh" else "\r\n")
mod = root / "mods" / name
shutil.copytree(mod, out / "Mod" / name)
text(mod / "README.txt", out / "README.txt", "\r\n")
text(mod / "README.txt", out / "Mod" / name / "README.txt", "\r\n")
update = out / "Game Update"
update.mkdir()
shutil.copy2(game, update / "avalanche-game.exe")
shutil.copy2(root / "LICENSE", update / "LICENSE.txt")
shutil.copy2(root / "Engine" / "assets" / "THIRD_PARTY_NOTICES.txt", update / "THIRD_PARTY_NOTICES.txt")

archive = out.parent / f"{title.replace(' ', '-')}-v{version}.zip"
with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for f in sorted(out.rglob("*")):
        if f.is_file():
            info = zipfile.ZipInfo.from_file(f, f.relative_to(out.parent).as_posix())
            info.compress_type = zipfile.ZIP_DEFLATED
            # (the shell scripts can be run where they are unzipped)
            info.create_system, info.external_attr = 3, (0o755 if f.suffix == ".sh" else 0o644) << 16
            z.writestr(info, f.read_bytes())
print(out, archive, f"{archive.stat().st_size / 1e6:.0f} MB", sep="\n")
