"""Puts a mod's own download together, without the game file, for people to add in the launcher:

    pack_mod.py enhanced-menus <out folder>

Makes <out folder>/<name>/ from mods/<name>, less what only the Enhanced Menus game file uses (the rider portraits)."""
import re
import shutil
import sys
from pathlib import Path

KEPT = ("button_icons", "equipmenticons")  # (the mod's own drawings)

name, out = sys.argv[1], Path(sys.argv[2])
mod = Path(__file__).resolve().parents[1] / name
to = out / name
if to.exists():
    sys.exit(f"{to} is there already: move it away first")
shutil.copytree(mod, to, ignore=lambda d, fs: [f for f in fs if Path(d).name == "textures" and f not in KEPT])
toml = (mod / "resource.toml").read_text("utf-8")
toml = re.sub(r'"[^"\n]+" = "textures/(?!button_icons|equipmenticons)[^\n]*\n', "", toml)
toml = re.sub(r"\n# Travis's portraits.*?base game's pictures\.\)\n", "", toml, flags=re.S)
toml = toml.replace("sharper button pictures and rider portraits (the character select's cards)", "sharper button pictures")
toml = re.sub(
    r'description = "[^\n]*',
    'description = "Your own menu background (a picture or a video), a cheat menu for single player (F1) and a music '
    'player for your own songs and the game\'s (F2)."',
    toml,
)
toml = re.sub(
    r"\A(?:#[^\n]*\n)+",
    "# Enhanced Menus for Project Avalanche v0.4.4: a menu background (Options > Mods), a cheat menu (F1) and a music\n"
    "# player (F2), on the game as it is. Check it with `ssx-assets mod check <folder>`.\n",
    toml,
)
toml = re.sub(r"\n# [^\n]*retro riders' portraits[^\n]*\n(?:#[^\n]*\n)*", "\n", toml)
(to / "resource.toml").write_text(toml, "utf-8", newline="\n")
readme = (Path(__file__).parent / f"{name}-mod-only.txt").read_text("utf-8")
(to / "README.txt").write_text(readme, "utf-8", newline="\r\n")
missing = [p for p in re.findall(r'= "(textures/[^"]+)"', toml) if not (to / p).exists()]
if missing:
    sys.exit(f"missing: {missing}")
print(to, sum(f.stat().st_size for f in to.rglob("*") if f.is_file()) // 1024, "KB")
