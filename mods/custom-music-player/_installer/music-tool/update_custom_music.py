"""
Update Custom Music  --  puts the songs from your Custom Music folder into Project Avalanche.

Run it (double-click "Update Custom Music.bat") whenever you add or remove songs, then (re)start the game. While the
game runs it isn't needed: the game starts it itself (--watch, hidden) and it takes in the songs you add to the folder,
remove from it or rename there, as you do.

What it does:
  1. reads settings.txt next to this file (your songs folder and a few options);
  2. finds every song in that folder (and its subfolders): OGG Vorbis, FLAC, WAV and MP3 go in as they are (the
     game plays MP3s itself: no quality lost); M4A, AAC, WMA, Opus and the like are converted to OGG first when
     ffmpeg is installed;
  3. writes the "custom-music" mod into Project Avalanche's Mods folder: the songs, one small file per song
     (its title, artist and when it plays), the mod's manifest, and the in-game overlay;
  4. switches the mod on in Project Avalanche's mod list if it isn't listed yet.

Songs keep the same id between runs (it comes from their place in your folder, and stays with a file you rename or
move), so the on/off switches in RiderNet's music menu, your favourites and your playlists stay with the right songs.

  --watch   follow the songs folder (the game starts it so): an update when the folder (or settings.txt, or the songs
            removed or deleted in the player) changes, until its input closes. Each says on a line of its own
            "@@working", then "@@updated <what changed>" (the package changed), "@@same" or "@@failed <why>".
"""
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
TEMPLATE = os.path.join(HERE, "mod")
MOD_FOLDER = "custom-music"
SETTINGS = os.path.join(HERE, "settings.txt")
WATCHING = "--watch" in sys.argv[1:]
POLL_SECONDS = 2

DIRECT = {".ogg", ".flac", ".wav", ".mp3"}
CONVERT = {".m4a", ".aac", ".wma", ".opus", ".webm", ".mp4", ".mka", ".aiff", ".aif", ".alac"}

# Project Avalanche's limits (ssx-content limits.rs, ssx-assets content/audio/decide.rs BUDGET).
MAX_FILE_BYTES = 512 << 20
# The stock game takes 1 GB of mods' music and 2 GB a package; the mod pack's game update raises them to 4 GB and 8 GB.
# settings.txt's music_budget_gb says which the game has (4 by default; 1 for a game without the patch).
MAX_PACKAGE_BYTES = 8 << 30
MUSIC_BUDGET_BYTES = 4 << 30
MUSIC_BUDGET_FILES = 2048
MAX_TEXT = 256
# A song is at most 30 minutes, and at most 640 MB once decoded (48 kHz stereo floats: about 29 minutes).
MAX_SECONDS = 1740
# Vorbis quality -> its usual bit rate (kbit/s). settings.txt's quality picks the highest at or under it.
KBPS = {0: 64, 1: 80, 2: 96, 3: 112, 4: 128, 5: 160, 6: 192, 7: 224, 8: 256, 9: 320}
DEFAULT_Q = 9

DEFAULT_SETTINGS = """\
# Custom Music settings. Lines are  name = value ; # starts a comment.

# The folder your songs are in (subfolders too). %USERPROFILE% and the like are filled in.
songs_folder = %USERPROFILE%\\Music\\SSX Custom Music

# When the game may draw your songs: races, trick events, survive events.
race_it = yes
trick_it = yes
survive_it = yes

# Also play them as the menus' music (after the first ride).
menu = yes

# Volume against the game's own songs (1.0 = the same).
gain = 1.0

# The game's own soundtrack: on = your songs are mixed in with it; off = only your songs play.
# (The overlay's "Game soundtrack" switch starts at this, and changes it for the session.)
game_soundtrack = on
""" + "\n"

# Settings added after the first version: written into an older settings.txt when it lacks them.
NEW_SETTINGS = {
    "quality": """
# The sound quality songs are converted at, in kbit/s: 64 to 320 (320 = the best; M4A, AAC and the like are
# converted to OGG; OGG, FLAC, WAV and MP3 play as they are). Lowered by itself (and MP3s converted too) when your
# songs wouldn't fit in the game's mod music.
quality = 320
""",
    "music_budget_gb": """
# How much mod music the game takes, in GB: 4 with the mod pack's game update, 1 without it.
music_budget_gb = 4
""",
}


def say(*a):
    print(*a, flush=True)


# ------------------------------------------------------------------ settings ----
def load_settings():
    if not os.path.exists(SETTINGS):
        with open(SETTINGS, "w", encoding="utf-8") as f:
            f.write(DEFAULT_SETTINGS)
    with open(SETTINGS, "r", encoding="utf-8-sig") as f:
        text = f.read()
    missing = [k for k in NEW_SETTINGS if not re.search(r"(?mi)^\s*%s\s*=" % k, text)]
    if missing:
        with open(SETTINGS, "a", encoding="utf-8") as f:
            f.write(("" if text.endswith("\n") else "\n") + "".join(NEW_SETTINGS[k] for k in missing))
    out = {}
    with open(SETTINGS, "r", encoding="utf-8-sig") as f:
        for line in f:
            line = line.split("#", 1)[0].strip() if not line.lstrip().startswith("songs_folder") else line.strip()
            if not line or "=" not in line or line.startswith("#"):
                continue
            k, v = line.split("=", 1)
            out[k.strip().lower()] = v.strip()
    yes = lambda k, d=True: out.get(k, "yes" if d else "no").lower() in ("yes", "true", "1", "on")
    try:
        gain = max(0.0, min(4.0, float(out.get("gain", "1.0"))))
    except ValueError:
        gain = 1.0
    try:
        kbps = float(out.get("quality", "320"))
    except ValueError:
        kbps = 320
    q = max([q for q, k in KBPS.items() if k <= kbps] or [min(KBPS)])
    try:
        budget_gb = max(0.25, min(8.0, float(out.get("music_budget_gb", "4"))))
    except ValueError:
        budget_gb = 4.0
    folder = os.path.expandvars(os.path.expanduser(out.get("songs_folder", "") or
                                                   os.path.join("%USERPROFILE%", "Music", "SSX Custom Music")))
    return {
        "folder": os.path.abspath(folder),
        "race_it": yes("race_it"),
        "trick_it": yes("trick_it"),
        "survive_it": yes("survive_it"),
        "menu": yes("menu"),
        "gain": gain,
        "game_soundtrack": yes("game_soundtrack"),
        "quality": q,
        "budget": int(budget_gb * (1 << 30)),
    }


# ------------------------------------------------------------- the game's folder ----
def app_dir():
    home = os.environ.get("PROJECT_AVALANCHE_HOME")
    if home:
        return home
    if sys.platform == "win32":
        base = os.environ.get("LOCALAPPDATA") or os.path.join(os.environ.get("USERPROFILE", "."), "AppData", "Local")
        return os.path.join(base, "Project Avalanche")
    if sys.platform == "darwin":
        return os.path.expanduser("~/Library/Application Support/Project Avalanche")
    base = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
    return os.path.join(base, "project-avalanche")


def game_running():
    if sys.platform != "win32":
        return False
    try:
        r = subprocess.run(["tasklist"], capture_output=True, text=True, timeout=5,
                           creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        return "avalanche-game" in r.stdout.lower()
    except Exception:
        return False


def register(app):
    """Adds the mod to mods.toml (switched on) if it isn't listed; leaves it alone if it is."""
    path = os.path.join(app, "mods.toml")
    text = ""
    if os.path.exists(path):
        with open(path, "r", encoding="utf-8") as f:
            text = f.read()
    if re.search(r'^\s*folder\s*=\s*"%s"\s*$' % re.escape(MOD_FOLDER), text, re.M):
        return False
    if not text.strip():
        text = "format = 1\n"
    if not text.endswith("\n"):
        text += "\n"
    text += '\n[[mods]]\nfolder = "%s"\nenabled = true\n' % MOD_FOLDER
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        f.write(text)
    os.replace(tmp, path)
    return True


# ------------------------------------------------------------------ the songs ----
def natural(name):
    """A file name's sort key: numbers in number order (2 before 10), case ignored."""
    return [(0, int(p), "") if p.isdigit() else (1, 0, p) for p in re.split(r"(\d+)", name.lower())]


def find_songs(folder):
    out = []
    for dirpath, dirs, files in os.walk(folder):
        dirs.sort(key=natural)
        for name in sorted(files, key=natural):
            ext = os.path.splitext(name)[1].lower()
            if ext in DIRECT or ext in CONVERT:
                full = os.path.join(dirpath, name)
                out.append((os.path.relpath(full, folder), full, ext))
    return out


def is_opus_ogg(path):
    try:
        with open(path, "rb") as f:
            return b"OpusHead" in f.read(256)
    except OSError:
        return False


def song_id(rel):
    return "s" + hashlib.md5(rel.replace("\\", "/").lower().encode("utf-8")).hexdigest()[:12]


def same_rel(rel):
    return rel.replace("\\", "/").lower()


def song_ids(found, state):
    """Each song's id: the one its file had (state.json knows each id's file); for a file not seen before, the id of a
    song whose file went missing with the same size and time (the file renamed or moved: its favourites, playlists,
    on/off switch and conversion stay with it); else a new one from its place in the folder."""
    by_rel = {}
    for sid, v in state.items():
        if v.get("rel"):
            by_rel.setdefault(same_rel(v["rel"]), sid)
    present = {same_rel(rel) for rel, _, _ in found}
    missing = {}
    for sid, v in state.items():
        if v.get("rel") and v.get("src") and same_rel(v["rel"]) not in present:
            missing.setdefault(tuple(v["src"][:2]), []).append(sid)
    ids, used = {}, set()
    for rel, full, _ext in found:
        sid = by_rel.get(same_rel(rel))
        if sid is None:
            try:
                st = os.stat(full)
                stamp = (st.st_size, int(st.st_mtime))
            except OSError:
                stamp = None
            moved = missing.get(stamp) if stamp else None
            sid = moved.pop(0) if moved else song_id(rel)
        if sid in used:
            sid = song_id(rel)  # (never two songs with one id)
        used.add(sid)
        ids[rel] = sid
    return ids


def tags(path, ffprobe):
    """(title, artist) from the file's tags when ffprobe can read them, else from its name
    ('Artist - Title.mp3' or just 'Title.mp3')."""
    title = artist = None
    if ffprobe:
        try:
            r = subprocess.run([ffprobe, "-v", "quiet", "-print_format", "json", "-show_format", "-show_streams", path],
                               capture_output=True, text=True, timeout=20, encoding="utf-8", errors="replace",
                               creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            info = json.loads(r.stdout or "{}")
            found = {}
            for src in [info.get("format", {})] + info.get("streams", []):
                for k, v in (src.get("tags") or {}).items():
                    found.setdefault(k.lower(), v)
            title = found.get("title")
            artist = found.get("artist") or found.get("album_artist")
        except Exception:
            pass
    if not title:
        stem = os.path.splitext(os.path.basename(path))[0]
        stem = re.sub(r"^\d{1,3}[\s._-]+", "", stem)  # a leading track number
        if " - " in stem and not artist:
            artist, title = [s.strip() for s in stem.split(" - ", 1)]
        else:
            title = stem.strip()
    return clean(title) or "Untitled", clean(artist)


def clean(s):
    if not s:
        return None
    s = "".join(ch for ch in str(s) if ch >= " " and ch != "\x7f").strip()
    b = s.encode("utf-8")
    if len(b) > MAX_TEXT:
        s = b[:MAX_TEXT - 3].decode("utf-8", "ignore") + "..."
    return s or None


def toml_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def lua_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def place(src, dst):
    """Hard-links src to dst when they're on the same drive (no extra space), else copies it."""
    if os.path.exists(dst):
        os.remove(dst)
    try:
        os.link(src, dst)
    except OSError:
        shutil.copy2(src, dst)


def convert(ffmpeg, src, dst, q):
    tmp = dst + ".part.ogg"
    r = subprocess.run([ffmpeg, "-y", "-v", "error", "-i", src, "-vn", "-map_metadata", "-1", "-ac", "2",
                        "-ar", "48000", "-c:a", "libvorbis", "-q:a", str(q), tmp],
                       capture_output=True, text=True, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    if r.returncode != 0 or not os.path.exists(tmp):
        if os.path.exists(tmp):
            os.remove(tmp)
        raise RuntimeError((r.stderr or "ffmpeg failed").strip().splitlines()[-1] if r.stderr else "ffmpeg failed")
    os.replace(tmp, dst)


# ----------------------------------------------------------------- durations ----
def duration(path, ffprobe):
    """Seconds of audio, or None: ffprobe when there is one, else the file's own header."""
    if ffprobe:
        try:
            r = subprocess.run([ffprobe, "-v", "quiet", "-print_format", "json", "-show_format", path],
                               capture_output=True, text=True, timeout=20,
                               creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            d = float(json.loads(r.stdout or "{}").get("format", {}).get("duration", 0))
            if d > 0:
                return d
        except Exception:
            pass
    try:
        ext = os.path.splitext(path)[1].lower()
        with open(path, "rb") as f:
            data = f.read()
        if ext == ".wav":
            return _wav_seconds(data)
        if ext == ".flac":
            return _flac_seconds(data)
        if ext == ".ogg":
            return _ogg_seconds(data)
    except Exception:
        pass
    return None


def _wav_seconds(d):
    import struct
    if d[:4] != b"RIFF" or d[8:12] != b"WAVE":
        return None
    o, rate_bytes, size = 12, None, None
    while o + 8 <= len(d):
        cid, n = d[o:o + 4], struct.unpack_from("<I", d, o + 4)[0]
        if cid == b"fmt ":
            rate_bytes = struct.unpack_from("<I", d, o + 16)[0]
        elif cid == b"data":
            size = min(n, len(d) - o - 8)
            break
        o += 8 + n + (n & 1)
    return size / rate_bytes if rate_bytes and size else None


def _flac_seconds(d):
    if d[:4] != b"fLaC":
        return None
    b = d[8 + 10:8 + 18]  # STREAMINFO: rate (20 bits), channels, bits, total samples (36 bits)
    v = int.from_bytes(b, "big")
    rate = v >> 44
    total = v & ((1 << 36) - 1)
    return total / rate if rate else None


def _ogg_seconds(d):
    import struct
    i = d.find(b"\x01vorbis")
    if i < 0:
        return None
    rate = struct.unpack_from("<I", d, i + 12)[0]
    last = d.rfind(b"OggS")
    if last < 0 or not rate:
        return None
    granule = struct.unpack_from("<q", d, last + 6)[0]
    return granule / rate if granule > 0 else None


# ------------------------------------------------------------ the game's songs ----
def game_data(app):
    try:
        with open(os.path.join(app, "settings.json"), "r", encoding="utf-8") as f:
            gd = json.load(f).get("game_data")
        if gd and os.path.isdir(os.path.join(gd, "big")):
            return gd
    except Exception:
        pass
    return app


def game_songs(app):
    """The disc's licensed songs [(id, title, artist)] from the game data's music_musicboxsonginfo.bin,
    as the game reads it (ssx-assets soundtrack/musicbox.rs, parse_song_info)."""
    big = os.path.join(game_data(app), "big")
    path = None
    if os.path.isdir(big):
        for arc in sorted(os.listdir(big)):
            p = os.path.join(big, arc, "data", "xenon", "audio", "music", "music_musicboxsonginfo.bin")
            if os.path.isfile(p):
                path = p
                break
    if not path:
        return []
    with open(path, "rb") as f:
        return parse_song_info(f.read())


def parse_song_info(d):
    import struct
    if d[:4] != b"MBSI":
        return []
    h = struct.unpack_from(">6I", d, 4)
    size, first = h[4], h[5]
    if size != 0x24:
        return []

    def cstr(o):
        e = d.index(b"\0", o)
        return d[o:e].decode("utf-8", "replace")

    out, end, o = [], len(d), first
    while o + size <= end:
        sid = struct.unpack_from(">I", d, o)[0]
        count, table = struct.unpack_from(">II", d, o + 28)
        end = min(end, table)
        info = {}
        for p in range(count):
            k, v = struct.unpack_from(">II", d, table + 8 * p)
            info[cstr(k)] = cstr(v)
        if info.get("Title"):
            out.append(("ssx:music/licensed/%d" % sid, clean(info["Title"]), clean(info.get("Artist"))))
        o += size
    return out


def removed_songs(app):
    """The songs removed in the player (DEL): the "removed" string in the mod's storage, one key per line."""
    return storage_lines(app, "removed")


def deleted_songs(app):
    """The songs deleted for good on the player's Removed songs page: the "deleted" string, one key per line."""
    return storage_lines(app, "deleted")


def recycle(path, folder):
    """Sends a file to the Recycle Bin (Windows); elsewhere, or if that fails, moves it into a folder beside your songs
    folder ("<songs folder> (deleted)"). True when it's gone from the songs folder."""
    if sys.platform == "win32":
        try:
            import ctypes
            from ctypes import wintypes

            class SHFILEOPSTRUCTW(ctypes.Structure):
                _fields_ = [("hwnd", wintypes.HWND), ("wFunc", wintypes.UINT), ("pFrom", wintypes.LPCWSTR),
                            ("pTo", wintypes.LPCWSTR), ("fFlags", ctypes.c_ushort), ("fAnyOperationsAborted", wintypes.BOOL),
                            ("hNameMappings", ctypes.c_void_p), ("lpszProgressTitle", wintypes.LPCWSTR)]
            FO_DELETE, FOF_SILENT, FOF_NOCONFIRMATION, FOF_ALLOWUNDO, FOF_NOERRORUI = 3, 0x4, 0x10, 0x40, 0x400
            op = SHFILEOPSTRUCTW(None, FO_DELETE, os.path.abspath(path) + "\0", None,
                                 FOF_SILENT | FOF_NOCONFIRMATION | FOF_ALLOWUNDO | FOF_NOERRORUI, False, None, None)
            if ctypes.windll.shell32.SHFileOperationW(ctypes.byref(op)) == 0 and not os.path.exists(path):
                return True
        except Exception:
            pass
    try:
        aside = os.path.normpath(folder) + " (deleted)"
        os.makedirs(aside, exist_ok=True)
        dst = os.path.join(aside, os.path.basename(path))
        n = 2
        while os.path.exists(dst):
            base, ext = os.path.splitext(os.path.basename(path))
            dst = os.path.join(aside, "%s (%d)%s" % (base, n, ext))
            n += 1
        shutil.move(path, dst)
        return True
    except OSError:
        return False


def storage_lines(app, wanted):
    """A string in the mod's storage, as a set of its lines.
    The storage file is the game's (ssx-script host/storage.rs): b"AVSTOR\\0\\1", a u32 LE count, then per entry a
    u8 key length, the key, a u32 LE value length and the value (codec: tag 4 = string, a varint length, the bytes),
    then a 32-byte checksum."""
    import struct
    path = os.path.join(app, "ScriptData", "local", MOD_FOLDER, "storage.bin")
    try:
        with open(path, "rb") as f:
            d = f.read()
    except OSError:
        return set()
    if len(d) < 44 or d[:8] != b"AVSTOR\x00\x01":
        return set()
    body = d[:-32]
    try:
        count = struct.unpack_from("<I", body, 8)[0]
        o = 12
        for _ in range(count):
            klen = body[o]
            key = body[o + 1:o + 1 + klen].decode("ascii", "replace")
            o += 1 + klen
            vlen = struct.unpack_from("<I", body, o)[0]
            o += 4
            v = body[o:o + vlen]
            o += vlen
            if key != wanted or not v or v[0] != 4:
                continue
            n, shift, i = 0, 0, 1
            while True:
                b = v[i]
                n |= (b & 0x7F) << shift
                i += 1
                if b < 0x80:
                    break
                shift += 7
            text = v[i:i + n].decode("utf-8", "replace")
            return {k for k in text.split("\n") if k}
    except (IndexError, struct.error):
        pass
    return set()


# ------------------------------------------------------------------ the update ----
def update():
    s = load_settings()
    folder = s["folder"]
    app = app_dir()
    if not os.path.isdir(app):
        say("Project Avalanche's folder isn't there:", app)
        say("Start Project Avalanche once (and set up its game data) first.")
        return 1
    os.makedirs(folder, exist_ok=True)
    found = find_songs(folder)
    say("Songs folder:", folder)
    if not found:
        say("\nNo songs in it yet. Put your songs there (OGG, FLAC, WAV, MP3, or M4A with ffmpeg installed),")
        say("then run Update Custom Music again (while the game runs, they're taken in by themselves).")
        if sys.platform == "win32" and not WATCHING:
            try:
                os.startfile(folder)
            except OSError:
                pass

    ffmpeg = shutil.which("ffmpeg")
    ffprobe = shutil.which("ffprobe")
    mod = os.path.join(app, "Mods", MOD_FOLDER)
    songs_dir = os.path.join(mod, "music")
    os.makedirs(songs_dir, exist_ok=True)
    old_dir = os.path.join(mod, "songs")  # (the first version's folder)
    if os.path.isdir(old_dir):
        shutil.rmtree(old_dir, ignore_errors=True)
    state_path = os.path.join(HERE, "state.json")
    try:
        with open(state_path, "r", encoding="utf-8") as f:
            state = json.load(f)
    except Exception:
        state = {}

    songs, skipped, keep = [], [], set()
    removed = removed_songs(app)
    deleted = deleted_songs(app)
    recycled = []  # your songs deleted for good in the player, sent to the Recycle Bin now
    left_out = []  # your songs removed in the player: listed for the player's Removed songs page, not in the game

    # 1. What each song is: its id, its length, whether it has to be converted.
    ids = song_ids(found, state)
    plan = []
    for rel, full, ext in found:
        sid = ids[rel]
        try:
            st = os.stat(full)
        except OSError:
            continue
        old = state.get(sid, {})
        src_stamp = [st.st_size, int(st.st_mtime)]
        if old.get("src") == src_stamp and old.get("seconds") and same_rel(old.get("rel") or "") == same_rel(rel):
            seconds, title, artist = old["seconds"], old.get("title"), old.get("artist")
        elif old.get("src") == src_stamp and old.get("seconds"):
            # (renamed: its name may be its title)
            seconds = old["seconds"]
            title, artist = tags(full, ffprobe)
        else:
            seconds = duration(full, ffprobe)
            title, artist = tags(full, ffprobe)
        fresh = False
        if sid in deleted:
            if old.get("src") == src_stamp:
                # Deleted for good in the player: the file goes to the Recycle Bin.
                if recycle(full, folder):
                    recycled.append(rel)
                    state.pop(sid, None)
                    continue
            else:
                fresh = True  # a new file of the same name: a song again
        if sid in removed and not fresh:
            left_out.append({"id": sid, "title": title, "artist": artist, "seconds": seconds})
            state[sid] = dict(old, src=src_stamp, seconds=seconds, title=title, artist=artist, rel=rel)
            keep.add(sid + ".removed")
            continue
        needs_convert = ext in CONVERT or (ext == ".ogg" and is_opus_ogg(full))
        if needs_convert and not ffmpeg:
            skipped.append((rel, "needs ffmpeg to convert to OGG"))
            continue
        if seconds and seconds > MAX_SECONDS:
            skipped.append((rel, "longer than %d minutes (the game's limit)" % (MAX_SECONDS // 60)))
            continue
        plan.append({"sid": sid, "rel": rel, "full": full, "ext": ext, "src": src_stamp, "seconds": seconds,
                     "title": title, "artist": artist, "convert": needs_convert,
                     "bytes": st.st_size, "fresh": fresh})

    # 2. The game plays at most so much mods' music in a ride or the menus (music_budget_gb). Songs that need
    #    converting are made OGG at your quality; when that (with the rest as they are) would be more than the
    #    budget, they're all made OGG at the highest quality that fits.
    budget = min(s["budget"], MAX_PACKAGE_BYTES - (64 << 20))
    gb = "%g GB" % round(budget / (1 << 30), 2)
    want_q = s["quality"]
    quality = None
    if ffmpeg:
        est = lambda q: sum((x["seconds"] or 240) * KBPS[q] * 125 for x in plan) * 1.04
        as_is = sum(x["bytes"] if not x["convert"] else (x["seconds"] or 240) * KBPS[want_q] * 125 * 1.04
                    for x in plan)
        if as_is > budget * 0.97:
            fits = [q for q in sorted(KBPS, reverse=True) if q <= want_q and est(q) <= budget * 0.97]
            quality = fits[0] if fits else min(KBPS)
            say("Your songs are more than the game's %s of mod music: making them all OGG at %d kbps to fit."
                % (gb, KBPS[quality]))
        else:
            say("Converting at %d kbps (the game takes %s of mod music)." % (KBPS[want_q], gb))

    # 3. The songs, converted or linked into the mod.
    total = 0
    for x in plan:
        sid, rel, full = x["sid"], x["rel"], x["full"]
        q = quality if quality is not None else (want_q if x["convert"] else None)
        out_ext = ".ogg" if q is not None else x["ext"]
        dst = os.path.join(songs_dir, sid + out_ext)
        stamp = [x["src"][0], x["src"][1], out_ext, q]
        old = state.get(sid, {})
        try:
            if old.get("stamp") != stamp or not os.path.exists(dst):
                say("  " + ("converting " if q is not None else "adding ") + rel)
                if q is not None:
                    convert(ffmpeg, full, dst, q)
                else:
                    place(full, dst)
        except Exception as e:
            skipped.append((rel, str(e)))
            continue
        size = os.path.getsize(dst)
        if size > MAX_FILE_BYTES:
            skipped.append((rel, "over 512 MB"))
            os.remove(dst)
            continue
        if total + size > budget:
            skipped.append((rel, "past the game's %s of mod music" % gb))
            os.remove(dst)
            continue
        total += size
        seconds = x["seconds"] or duration(dst, ffprobe)
        state[sid] = {"stamp": stamp, "src": x["src"], "title": x["title"], "artist": x["artist"], "rel": rel,
                      "seconds": seconds}
        songs.append({"id": sid, "file": "music/" + sid + out_ext, "title": x["title"], "artist": x["artist"],
                      "seconds": seconds, "fresh": x.get("fresh", False)})
        keep.add(sid + out_ext)
        keep.add(sid + ".toml")

    # One small file per song: what the game reads for its title, artist and when it plays.
    for song in songs:
        lines = ['type = "song"', "file = " + toml_str(song["file"]), "Title = " + toml_str(song["title"])]
        if song["artist"]:
            lines.append("Artist = " + toml_str(song["artist"]))
        lines += ["RaceIt = %s" % str(s["race_it"]).lower(), "TrickIt = %s" % str(s["trick_it"]).lower(),
                  "SurviveIt = %s" % str(s["survive_it"]).lower(), "menu = %s" % str(s["menu"]).lower(),
                  "gain = %s" % repr(float(s["gain"]))]
        with open(os.path.join(songs_dir, song["id"] + ".toml"), "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(lines) + "\n")

    # Whatever isn't one of the songs any more goes.
    keep.add("game_soundtrack_off.toml")
    for name in os.listdir(songs_dir):
        if name not in keep:
            try:
                os.remove(os.path.join(songs_dir, name))
            except OSError:
                pass
    state = {k: v for k, v in state.items() if k + ".toml" in keep or k + ".removed" in keep}
    with open(state_path, "w", encoding="utf-8") as f:
        json.dump(state, f, indent=1)

    # The mod's own files (the overlay), then its manifest with one [add] line per song.
    for dirpath, _dirs, files in os.walk(TEMPLATE):
        rel_dir = os.path.relpath(dirpath, TEMPLATE)
        for name in files:
            if name == "resource.toml" or (rel_dir == "lib" and name == "songs.luau"):
                continue
            dst_dir = os.path.join(mod, rel_dir) if rel_dir != "." else mod
            os.makedirs(dst_dir, exist_ok=True)
            shutil.copyfile(os.path.join(dirpath, name), os.path.join(dst_dir, name))
    with open(os.path.join(TEMPLATE, "resource.toml"), "r", encoding="utf-8") as f:
        manifest = f.read().rstrip("\n") + "\n"
    manifest = re.sub(r"(?m)^game_soundtrack = .*$", "game_soundtrack = %s" % str(s["game_soundtrack"]).lower(),
                      manifest)
    off = os.path.join(songs_dir, "game_soundtrack_off.toml")
    # The player's icons (icons/*.png), as textures it draws.
    icon_dir = os.path.join(TEMPLATE, "icons")
    icons = sorted(n[:-4] for n in os.listdir(icon_dir) if n.endswith(".png")) if os.path.isdir(icon_dir) else []
    if icons or songs:
        manifest += "\n# Written by Update Custom Music: the player's icons, then one line per song.\n[add]\n"
        manifest += "".join('"texture/%s" = "icons/%s.png"\n' % (n, n) for n in icons)
    if songs:
        manifest += "".join('"music/%s" = "music/%s.toml"\n' % (x["id"], x["id"]) for x in songs)
        if not s["game_soundtrack"]:
            # The game's soundtrack off: a playlist that replaces the disc's songs (`replace = true`), whose one
            # entry is held to a drop that doesn't exist, so it never plays itself.
            with open(off, "w", encoding="utf-8", newline="\n") as f:
                f.write('type = "playlist"\nreplace = true\n\n[[song]]\nfile = %s\n'
                        'Title = "Game soundtrack off (Custom Music)"\nmenu = false\n'
                        'drops = ["%s:drop/never"]\n' % (toml_str(songs[0]["file"]), MOD_FOLDER))
            manifest += '"music/game-soundtrack-off" = "music/game_soundtrack_off.toml"\n'
    if os.path.exists(off) and (s["game_soundtrack"] or not songs):
        os.remove(off)
    with open(os.path.join(mod, "resource.toml"), "w", encoding="utf-8", newline="\n") as f:
        f.write(manifest)
    def row(id_, title, artist, seconds, order, out=False, fresh=False):
        art = lua_str(artist) if artist else "nil"
        sec = ("%.1f" % seconds) if seconds else "nil"
        return "        { id = %s, title = %s, artist = %s, seconds = %s, order = %d%s%s }," % (
            lua_str(id_), lua_str(title), art, sec, order, ", out = true" if out else "",
            ", fresh = true" if fresh else "")

    # Each song's place in your songs folder (file names in number order, so 2 comes before 10): the player's
    # "custom order" sort.
    place_of = {ids[rel]: i + 1 for i, (rel, _, _) in enumerate(found)}

    lib = ["-- Written by \"Update Custom Music\": the songs this package adds. Don't edit by hand.",
           "return {", "    folder = %s," % lua_str(folder), "    songs = {"]
    for x in sorted(songs, key=lambda x: ((x["artist"] or "").lower(), x["title"].lower())):
        lib.append(row(x["id"], x["title"], x["artist"], x["seconds"], place_of.get(x["id"], 0),
                       fresh=x.get("fresh", False)))
    # Removed in the player: not in the game, listed so the player can put them back.
    for x in sorted(left_out, key=lambda x: ((x["artist"] or "").lower(), (x["title"] or "").lower())):
        lib.append(row(x["id"], x["title"] or x["id"], x["artist"], x["seconds"], place_of.get(x["id"], 0), out=True))
    lib += ["    },", "    -- The game's own licensed songs (from your game data).", "    game = {"]
    try:
        disc = game_songs(app)
    except Exception as e:
        disc = []
        say("(The game's song list couldn't be read: %s)" % e)
    for n, (gid, title, artist) in enumerate(disc):
        lib.append(row(gid, title, artist, None, n + 1))
    lib += ["    },", "}"]
    os.makedirs(os.path.join(mod, "lib"), exist_ok=True)
    with open(os.path.join(mod, "lib", "songs.luau"), "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lib) + "\n")

    # The same list for the game to hand the player while it runs (getCustomMusicSongs), one song a line:
    # "m" (yours) or "g" (the game's), the id, the title, the artist, the seconds, its place, then "o" (out: removed in
    # the player) and "f" (fresh: back after it was deleted). The first line is the songs folder.
    def tsv(kind, id_, title, artist, seconds, order, out=False, fresh=False):
        flags = ("o" if out else "") + ("f" if fresh else "")
        sec = ("%.1f" % seconds) if seconds else ""
        return "\t".join([kind, id_, title or id_, artist or "", sec, str(order), flags])

    rows = ["folder\t" + folder]
    for x in sorted(songs, key=lambda x: ((x["artist"] or "").lower(), x["title"].lower())):
        rows.append(tsv("m", x["id"], x["title"], x["artist"], x["seconds"], place_of.get(x["id"], 0),
                        fresh=x.get("fresh", False)))
    for x in sorted(left_out, key=lambda x: ((x["artist"] or "").lower(), (x["title"] or "").lower())):
        rows.append(tsv("m", x["id"], x["title"], x["artist"], x["seconds"], place_of.get(x["id"], 0), out=True))
    for n, (gid, title, artist) in enumerate(disc):
        rows.append(tsv("g", gid, title, artist, None, n + 1))
    with open(os.path.join(mod, "lib", "songs.tsv"), "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(rows) + "\n")

    # Where this updater is, for the game to start it while it runs (Windows: the game's own platform).
    watch_txt = os.path.join(mod, "watch.txt")
    if sys.platform == "win32":
        with open(watch_txt, "w", encoding="utf-8", newline="\n") as f:
            f.write(sys.executable + "\n" + os.path.abspath(__file__) + "\n")
    elif os.path.exists(watch_txt):
        os.remove(watch_txt)

    added = register(app)

    say("")
    say("%d song%s in the game (%.0f MB)." % (len(songs), "" if len(songs) == 1 else "s", total / 1e6))
    if recycled:
        say("%d song%s you deleted in the player sent to the Recycle Bin:" % (len(recycled), "" if len(recycled) == 1 else "s"))
        for rel in recycled:
            say("   ", rel)
    if left_out:
        say("%d song%s you removed in the player left out (put them back on its Removed songs page)."
            % (len(left_out), "" if len(left_out) == 1 else "s"))
    say("The game's own soundtrack: %s (%d songs)." % ("on" if s["game_soundtrack"] else "OFF", len(disc)))
    if total > budget or len(songs) > MUSIC_BUDGET_FILES:
        say("Note: a ride takes at most %s / 2,048 songs of mods' music; songs past that are left out of a ride."
            % gb)
    if skipped:
        say("\nLeft out:")
        for rel, why in skipped:
            say("  %s: %s" % (rel, why))
        if any("ffmpeg" in why for _r, why in skipped):
            say("\nTo add M4A/AAC songs, install ffmpeg (in PowerShell: winget install ffmpeg), then run this again.")
    if added:
        say("\nThe Custom Music mod was added to Project Avalanche's mod list and switched on.")
    say("\nIn the game: F2 opens the Custom Music Player. RiderNet's music menu switches songs on and off.")
    if game_running() and not WATCHING:
        say("Project Avalanche is running: it takes the changes in by itself in a moment (a game started before")
        say("this version of the mod needs a restart).")
    return 0


# ------------------------------------------------------------------- following ----
def songs_list(app):
    """{id: (title, artist)} of your songs in the game, from the package's songs.tsv."""
    out = {}
    try:
        with open(os.path.join(app, "Mods", MOD_FOLDER, "lib", "songs.tsv"), "r", encoding="utf-8") as f:
            for line in f:
                p = line.rstrip("\n").split("\t")
                if len(p) >= 7 and p[0] == "m" and "o" not in p[6]:
                    out[p[1]] = (p[2], p[3])
    except OSError:
        pass
    return out


def package_print(app):
    """What the game reads of the package: its manifest, its song list and its music files (and state.json: each
    song's file as it was taken in, for a song whose file was written over)."""
    mod = os.path.join(app, "Mods", MOD_FOLDER)
    h = hashlib.md5()
    for path in (os.path.join(mod, "resource.toml"), os.path.join(mod, "lib", "songs.tsv"),
                 os.path.join(HERE, "state.json")):
        try:
            with open(path, "rb") as f:
                h.update(f.read())
        except OSError:
            h.update(b"-")
    music = os.path.join(mod, "music")
    if os.path.isdir(music):
        for name in sorted(os.listdir(music)):
            full = os.path.join(music, name)
            try:
                if name.endswith(".toml"):  # (written every time: what's in it)
                    with open(full, "rb") as f:
                        h.update(name.encode("utf-8") + f.read())
                else:  # (a song's file: written only when it changed)
                    st = os.stat(full)
                    h.update(("%s %d %d\n" % (name, st.st_size, st.st_mtime_ns)).encode("utf-8"))
            except OSError:
                pass
    return h.hexdigest()


def folder_print(app):
    """What an update reads: the songs in the songs folder (names, sizes, times), settings.txt, and the songs removed
    or deleted in the player."""
    try:
        folder = load_settings()["folder"]
    except Exception:
        folder = ""
    songs = []
    if folder and os.path.isdir(folder):
        for dirpath, _dirs, files in os.walk(folder):
            for name in files:
                if os.path.splitext(name)[1].lower() in DIRECT | CONVERT:
                    full = os.path.join(dirpath, name)
                    try:
                        st = os.stat(full)
                    except OSError:
                        continue
                    songs.append((os.path.relpath(full, folder), st.st_size, st.st_mtime_ns))
    try:
        settings = os.stat(SETTINGS).st_mtime_ns
    except OSError:
        settings = 0
    return (folder, tuple(sorted(songs)), settings, tuple(sorted(removed_songs(app))),
            tuple(sorted(deleted_songs(app))))


def what_changed(before, after):
    added = [k for k in after if k not in before]
    gone = [k for k in before if k not in after]
    renamed = [k for k in after if k in before and after[k] != before[k]]
    parts = []
    if added:
        parts.append("%d song%s added" % (len(added), "" if len(added) == 1 else "s"))
    if gone:
        parts.append("%d removed" % len(gone))
    if renamed:
        parts.append("%d renamed" % len(renamed))
    return ", ".join(parts) or "songs updated"


def watch():
    """Follows the songs folder until this process's input closes (the game ended)."""
    import threading

    def until_closed():
        try:
            while sys.stdin.buffer.read(1):
                pass
        except Exception:
            pass
        os._exit(0)

    threading.Thread(target=until_closed, daemon=True).start()
    app = app_dir()
    last, pending, first = None, None, True
    while True:
        try:
            now = folder_print(app)
        except Exception:
            now = None
        if first or (now != last and now == pending):
            first, pending = False, None
            say("@@working")
            before, songs_before = package_print(app), songs_list(app)
            try:
                code = update()
            except Exception as e:
                code, why = 1, str(e)
            else:
                why = "the update stopped (see the game's log)"
            if code != 0:
                say("@@failed " + why.replace("\n", " "))
            elif package_print(app) != before:
                say("@@updated " + what_changed(songs_before, songs_list(app)))
            else:
                say("@@same")
            # (what the update did itself, such as sending deleted songs to the Recycle Bin, isn't a change)
            try:
                last = folder_print(app)
            except Exception:
                last = now
        elif now != last:
            pending = now
        else:
            pending = None
        time.sleep(POLL_SECONDS)


if __name__ == "__main__":
    if WATCHING:
        watch()
    try:
        code = update()
    except Exception as e:
        import traceback
        traceback.print_exc()
        say("\nSomething went wrong:", e)
        code = 1
    sys.exit(code)
