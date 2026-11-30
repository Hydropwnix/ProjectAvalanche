#!/usr/bin/env bash
# Installer for Hydropwnix's Project Avalanche mods, on Linux: the Linux version of Project Avalanche, or the Windows
# version run through Wine or Proton. Started by INSTALL.sh / UNINSTALL.sh next to this folder:
#   installer.sh cheatmenu|music|ui|skipintros|background|eventmenus|hiddenmaps|enhancedmenus install|uninstall
# It does what installer.ps1 does on Windows: for the Linux version with its own game (game-update/linux/avalanche-game)
# and its folder (~/.local/share/project-avalanche), for the Windows version inside the Wine prefix it runs in.

set -u

PACKAGE="${1:-}"
MODE="${2:-install}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# The official Project Avalanche build the game update is made from (v0.4.2).
BASE_BUILD="5e9dac6ed0d610667596c715a80cb2cb6f6df51e"
BASE_VERSION="v0.4.2"
# This game update's own number (newer updates have bigger numbers): an older package never replaces a newer one.
UPDATE_NUMBER=20261129
STAMP_NAME="hydropwnix-game-update.txt"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/hydropwnix-ssx-mods"
REMEMBER="$CONFIG_DIR/game-folder.txt"

case "$PACKAGE" in
    cheatmenu) TITLE="Cheat Menu" ;;
    music) TITLE="Custom Music Player" ;;
    ui) TITLE="Clean UI & Fixes" ;;
    skipintros) TITLE="Skip Intros" ;;
    background) TITLE="Custom Menu Background" ;;
    eventmenus) TITLE="Custom Event Menus" ;;
    hiddenmaps) TITLE="Hidden Maps" ;;
    enhancedmenus) TITLE="Enhanced Menus" ;;
    *) echo "Unknown package: $PACKAGE" >&2; exit 2 ;;
esac
# Every Hydropwnix mod folder (in Project Avalanche's Mods folder) and the package it comes from.
ALL_MODS=("avalanche-menu:Cheat Menu" "custom-music:Custom Music Player" "custom-menu-background:Custom Menu Background"
          "skip-intros:Skip Intros" "custom-event-menus:Custom Event Menus" "hidden-maps:Hidden Maps"
          "hd-icons:HD Icons" "enhanced-menus:Enhanced Menus")
# The mods Enhanced Menus has in it (each one's own folder, removed when it's installed).
IN_ENHANCED_MENUS=(skip-intros custom-event-menus hidden-maps hd-icons custom-rider-select rider-portraits)

# ------------------------------------------------------------------------------------------------ helpers ----
if [ -t 1 ]; then
    C_CYAN=$'\e[36m'; C_GREEN=$'\e[32m'; C_YELLOW=$'\e[33m'; C_RED=$'\e[31m'; C_WHITE=$'\e[97m'; C_OFF=$'\e[0m'
else
    C_CYAN=""; C_GREEN=""; C_YELLOW=""; C_RED=""; C_WHITE=""; C_OFF=""
fi
say() { printf '%s%s%s\n' "${2:-}" "$1" "$C_OFF"; }
step() { echo; say ">> $1" "$C_CYAN"; }
good() { say "   OK  $1" "$C_GREEN"; }
warn() { say "   !   $1" "$C_YELLOW"; }
fail() {
    echo
    say "   X   $1" "$C_RED"
    say "       Nothing else was changed. See TROUBLESHOOTING in README.txt." "$C_RED"
    exit 1
}

ask_yes_no() {
    local a
    while true; do
        read -r -p "   $1 [Y/N] " a || return 1
        case "$a" in [Yy]*) return 0 ;; [Nn]*) return 1 ;; esac
    done
}

wait_game_closed() {
    while pgrep -i "^avalanche-game" >/dev/null 2>&1; do
        warn "Project Avalanche is running. Close the game, then press Enter."
        read -r _ || break
    done
}

sha() { sha256sum "$1" 2>/dev/null | cut -d' ' -f1 | tr '[:lower:]' '[:upper:]'; }

# --------------------------------------------------------------------------------------- the game folder ----
# The Linux version: avalanche-game (a Linux program) next to the launcher, project-avalanche. The Windows version
# (through Wine or Proton): avalanche-game.exe.
is_linux_game_folder() { [ -n "${1:-}" ] && [ -f "$1/avalanche-game" ] && [ ! -f "$1/avalanche-game.exe" ]; }
is_windows_game_folder() { [ -n "${1:-}" ] && [ -f "$1/avalanche-game.exe" ]; }
is_game_folder() { is_windows_game_folder "${1:-}" || is_linux_game_folder "${1:-}"; }
game_kind() { if is_linux_game_folder "$1"; then echo "Linux version"; else echo "Windows version, through Wine/Proton"; fi; }

pick_folder() {
    if command -v zenity >/dev/null 2>&1 && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
        zenity --file-selection --directory \
            --title="Pick the Project Avalanche folder (with avalanche-game or avalanche-game.exe in it)" 2>/dev/null
        return
    fi
    if command -v kdialog >/dev/null 2>&1 && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
        kdialog --getexistingdirectory "$HOME" --title "Pick the Project Avalanche folder" 2>/dev/null
        return
    fi
    local d
    read -r -p "   Type (or drag in) the folder's path: " d || return
    d="${d%\'}"; d="${d#\'}"; d="${d%\"}"; d="${d#\"}"; d="${d%/}"
    echo "${d/#\~/$HOME}"
}

# The user's own folders (where the Linux version is usually unpacked) and where Wine prefixes usually are (Wine,
# Steam/Proton, Lutris, Bottles, Heroic).
search_roots() {
    local package_root parent
    package_root="$(dirname "$HERE")"
    parent="$(dirname "$package_root")"
    printf '%s\n' "$parent" "$HOME" "$HOME/Desktop" "$HOME/Downloads" "$HOME/Documents" "$HOME/Games" "$HOME/games" \
        "$HOME/Applications" "$HOME/.local/opt" "/opt" \
        "${WINEPREFIX:-$HOME/.wine}" "$HOME/.wine" \
        "$HOME/.steam/steam/steamapps/compatdata" "$HOME/.local/share/Steam/steamapps/compatdata" \
        "$HOME/.var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/compatdata" \
        "$HOME/.local/share/lutris" "$HOME/.local/share/bottles/bottles" \
        "$HOME/.var/app/com.usebottles.bottles/data/bottles/bottles" "$HOME/Games/Heroic/Prefixes" \
        "$HOME/.local/share/wineprefixes" "/mnt" "/media/${USER:-$(id -un)}" | awk '!seen[$0]++'
}

find_game_folder() {
    if [ -f "$REMEMBER" ]; then
        local d
        d="$(head -n1 "$REMEMBER")"
        if is_game_folder "$d"; then
            say "   Your game folder (from last time): $d"
            if ask_yes_no "Use this folder?"; then GAME="$d"; return; fi
        fi
    fi
    say "   Looking for Project Avalanche (a few seconds)..."
    local package_root found=() r f
    package_root="$(dirname "$HERE")"
    while IFS= read -r r; do
        [ -d "$r" ] || continue
        while IFS= read -r f; do
            f="$(dirname "$f")"
            case "$f" in "$package_root"*|*/_installer*|*/deps|*/target/*|*/Trash/*) continue ;; esac
            is_game_folder "$f" && found+=("$f")
        done < <(find "$r" -maxdepth "$(case "$r" in "$HOME"|/opt) echo 4 ;; /mnt*|/media*) echo 6 ;; *) echo 9 ;; esac)" \
                     \( -name "avalanche-game.exe" -o -name "avalanche-game" \) -type f 2>/dev/null)
    done < <(search_roots)
    # (once each)
    mapfile -t found < <(printf '%s\n' "${found[@]}" | awk 'NF && !seen[$0]++')
    if [ "${#found[@]}" -gt 0 ]; then
        echo
        say "   Found Project Avalanche in:"
        local i
        for i in "${!found[@]}"; do say "     $((i + 1))) ${found[$i]}   ($(game_kind "${found[$i]}"))" "$C_WHITE"; done
        say "     0) Somewhere else (pick the folder myself)" "$C_WHITE"
        local a
        while true; do
            read -r -p "   Which one? Type its number: " a || break
            if [[ "$a" =~ ^[0-9]+$ ]]; then
                if [ "$a" -ge 1 ] && [ "$a" -le "${#found[@]}" ]; then GAME="${found[$((a - 1))]}"; return; fi
                [ "$a" -eq 0 ] && break
            fi
        done
    else
        warn "Couldn't find it by myself."
    fi
    local d
    while true; do
        say "   Pick the folder Project Avalanche is in (the one with project-avalanche and avalanche-game in it, or"
        say "   with 'Project Avalanche.exe' for the Windows version)."
        d="$(pick_folder)"
        [ -n "$d" ] || fail "No folder picked."
        if is_game_folder "$d"; then GAME="$d"; return; fi
        warn "There's no avalanche-game (or avalanche-game.exe) in $d. Try again."
    done
}

get_game_folder() {
    [ -n "${GAME:-}" ] && return
    step "Finding your Project Avalanche folder"
    find_game_folder
    mkdir -p "$CONFIG_DIR" && printf '%s\n' "$GAME" > "$REMEMBER"
    set_game_names
    good "Game folder: $GAME ($(game_kind "$GAME"))"
}

# The game's file names: the Linux version's, or the Windows version's (.exe).
EXE=""; ORIGINAL=""; UPDATE_SRC=""
set_game_names() {
    if is_linux_game_folder "$GAME"; then
        EXE="avalanche-game"; ORIGINAL="avalanche-game.original"; UPDATE_SRC="$HERE/game-update/linux/avalanche-game"
    else
        EXE="avalanche-game.exe"; ORIGINAL="avalanche-game.original.exe"; UPDATE_SRC="$HERE/game-update/avalanche-game.exe"
    fi
}

# --------------------------------------------------------------------------------- the game's own folder ----
# Where the game keeps its settings, saves and mods. The Linux version: ~/.local/share/project-avalanche
# ($XDG_DATA_HOME/project-avalanche). The Windows version: %LOCALAPPDATA%\Project Avalanche in the Wine prefix it
# runs in. PROJECT_AVALANCHE_HOME (the game's own override) picks it outright.
APP=""
find_app_dir() {
    [ -n "$APP" ] && return
    if [ -n "${PROJECT_AVALANCHE_HOME:-}" ] && [ -d "$PROJECT_AVALANCHE_HOME" ]; then APP="$PROJECT_AVALANCHE_HOME"; return; fi
    get_game_folder
    if is_linux_game_folder "$GAME"; then
        APP="${XDG_DATA_HOME:-$HOME/.local/share}/project-avalanche"
        [ -d "$APP" ] || fail "Project Avalanche isn't set up yet ($APP doesn't exist).
       Start Project Avalanche once, set up your game data and get to the main menu, then run this again.
       (If its folder is somewhere else, run this with PROJECT_AVALANCHE_HOME set to it.)"
        good "Project Avalanche's own folder: $APP"
        return
    fi
    local prefixes=() found=() p d
    # (the game's own prefix first: the folder it's in, when that's inside one)
    case "$GAME" in */drive_c/*) prefixes+=("${GAME%%/drive_c/*}") ;; esac
    if [ "${#prefixes[@]}" -eq 0 ]; then
        prefixes+=("${WINEPREFIX:-$HOME/.wine}" "$HOME/.wine")
        while IFS= read -r p; do prefixes+=("$(dirname "$p")"); done < <(
            for r in "$HOME/.steam/steam/steamapps/compatdata" "$HOME/.local/share/Steam/steamapps/compatdata" \
                "$HOME/.var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/compatdata" \
                "$HOME/.local/share/bottles/bottles" "$HOME/.var/app/com.usebottles.bottles/data/bottles/bottles" \
                "$HOME/Games/Heroic/Prefixes" "$HOME/.local/share/wineprefixes" "$HOME/Games"; do
                [ -d "$r" ] && find "$r" -maxdepth 4 -type d -name drive_c 2>/dev/null
            done)
    fi
    for p in "${prefixes[@]}"; do
        for d in "$p"/drive_c/users/*/AppData/Local/"Project Avalanche" \
                 "$p"/drive_c/users/*/"Local Settings/Application Data/Project Avalanche"; do
            [ -d "$d" ] && found+=("$d")
        done
    done
    mapfile -t found < <(printf '%s\n' "${found[@]}" | awk 'NF && !seen[$0]++')
    if [ "${#found[@]}" -eq 1 ]; then
        APP="${found[0]}"
    elif [ "${#found[@]}" -gt 1 ]; then
        echo
        say "   Project Avalanche's settings and saves are in more than one Wine prefix:"
        local i a
        for i in "${!found[@]}"; do say "     $((i + 1))) ${found[$i]}" "$C_WHITE"; done
        while true; do
            read -r -p "   Which one does your game use? Type its number: " a || break
            if [[ "$a" =~ ^[0-9]+$ ]] && [ "$a" -ge 1 ] && [ "$a" -le "${#found[@]}" ]; then APP="${found[$((a - 1))]}"; break; fi
        done
    fi
    [ -n "$APP" ] || fail "Project Avalanche isn't set up in its Wine prefix yet (no AppData/Local/Project Avalanche folder).
       Start Project Avalanche once through Wine/Proton, set up your game data and get to the main menu,
       then run this again. (If it's set up somewhere unusual, run this with PROJECT_AVALANCHE_HOME set to it.)"
    good "Project Avalanche's own folder: $APP"
}

require_game_data() {
    find_app_dir
    mkdir -p "$APP/Mods"
}

# ----------------------------------------------------------------------------------------- the game update ----
install_game_update() {
    get_game_folder
    step "Installing the game update (Project Avalanche $BASE_VERSION + Hydropwnix's fixes and mod support)"
    wait_game_closed
    local src="$UPDATE_SRC" dst="$GAME/$EXE"
    local backup="$GAME/$ORIGINAL" stamp="$GAME/$STAMP_NAME" ours="$GAME/hydropwnix-game-update.hash"
    local readme="$GAME/README.txt"
    [ -f "$src" ] || fail "This package has no game update for the $(game_kind "$GAME") ($src is missing).
       The mods need the game update: get a newer package (one with game-update/linux in _installer), or
       run the Windows version of Project Avalanche through Wine or Proton (Steam: add it as a non-Steam
       game, Proton on), then run this again and pick that folder."
    if [ "$(sha "$src")" = "$(sha "$dst")" ]; then
        printf '%s\r\n' "$UPDATE_NUMBER" > "$stamp" 2>/dev/null
        good "Already installed."
        return
    fi
    # A newer update from another Hydropwnix package is kept (it has everything this one has).
    local installed=0
    [ -f "$stamp" ] && installed="$(tr -dc '0-9' < "$stamp")"
    if [ "${installed:-0}" -gt "$UPDATE_NUMBER" ] 2>/dev/null; then
        good "A newer game update ($installed) is already installed by another package: kept."
        return
    fi
    local build=""
    [ -f "$readme" ] && build="$(grep -o -E 'test build [0-9a-f]{40}' "$readme" | head -n1 | awk '{print $3}')"
    if [ -n "$build" ] && [ "$build" != "$BASE_BUILD" ]; then
        warn "This game update is made for Project Avalanche $BASE_VERSION, but this folder looks like a different version."
        warn "Installing it anyway swaps the game for $BASE_VERSION with the fixes (your save and settings are kept)."
        ask_yes_no "Install it anyway?" || fail "Stopped: nothing was changed."
    fi
    # The game in the folder is the official one (not a Hydropwnix update) unless it's the update last installed:
    # an official game (a new version installed over an older update, say) is the one kept as the original.
    local current last_ours="" official=0
    current="$(sha "$dst")"
    [ -f "$ours" ] && last_ours="$(tr -d '\r\n ' < "$ours")"
    if [ -z "$last_ours" ] && [ "$build" = "$BASE_BUILD" ]; then official=1; fi
    if [ ! -f "$backup" ] || { [ -n "$last_ours" ] && [ "$current" != "$last_ours" ]; } || [ "$official" = 1 ]; then
        cp -f "$dst" "$backup" || fail "Couldn't save your original game as $backup."
        good "Your original game saved as $ORIGINAL (the uninstaller puts it back)."
    fi
    cp -f "$src" "$dst" || fail "Couldn't copy the game update into $GAME."
    chmod +x "$dst" 2>/dev/null
    printf '%s\r\n' "$UPDATE_NUMBER" > "$stamp" 2>/dev/null
    printf '%s\r\n' "$(sha "$dst")" > "$ours" 2>/dev/null
    good "Game update installed."
}

restore_game() {
    get_game_folder
    local backup="$GAME/$ORIGINAL"
    if [ ! -f "$backup" ]; then
        warn "No saved original game in $GAME ($ORIGINAL), so the game stays as it is."
        return
    fi
    wait_game_closed
    cp -f "$backup" "$GAME/$EXE" || fail "Couldn't put back the original game."
    rm -f "$backup" "$GAME/$STAMP_NAME" "$GAME/hydropwnix-game-update.hash"
    good "The original game is back."
}

# ---------------------------------------------------------------------------------------------- the mods ----
# mods.toml: one [[mods]] block a mod, `folder = "name"` and `enabled = true|false`.
register_mod() {
    local toml="$APP/mods.toml" tmp
    tmp="$(mktemp)"
    [ -f "$toml" ] || printf 'format = 1\n' > "$toml"
    awk -v name="$1" '
        { sub(/\r$/, "") }
        /^[ \t]*\[\[mods\]\]/ { inmods = 1; mine = 0 }
        inmods && $0 ~ "^[ \t]*folder[ \t]*=[ \t]*\"" name "\"" { mine = 1; found = 1 }
        inmods && mine && /^[ \t]*enabled[ \t]*=/ { $0 = "enabled = true"; mine = 0 }
        { print }
        END { if (!found) printf "\n[[mods]]\nfolder = \"%s\"\nenabled = true\n", name }
    ' "$toml" > "$tmp" && cat "$tmp" > "$toml"
    rm -f "$tmp"
}

unregister_mod() {
    local toml="$APP/mods.toml" tmp
    [ -f "$toml" ] || return
    tmp="$(mktemp)"
    # (blocks kept whole, but this mod's; the file kept tidy)
    awk -v name="$1" '
        function flush() { if (block != "" && !drop) out = out block; block = ""; drop = 0 }
        { sub(/\r$/, "") }
        /^[ \t]*\[\[mods\]\]/ { flush(); inblock = 1 }
        !inblock { out = out $0 "\n"; next }
        { block = block $0 "\n"; if ($0 ~ "^[ \t]*folder[ \t]*=[ \t]*\"" name "\"") drop = 1 }
        END { flush(); sub(/\n+$/, "\n", out); printf "%s", out }
    ' "$toml" > "$tmp" && cat "$tmp" > "$toml"
    rm -f "$tmp"
}

install_mod() {
    step "Installing the $TITLE mod"
    require_game_data
    wait_game_closed
    local dst="$APP/Mods/$1"
    rm -rf "$dst"
    cp -r "$HERE/mods/$1" "$dst" || fail "Couldn't copy the mod into $APP/Mods."
    register_mod "$1"
    good "Installed in $dst and switched on."
}

uninstall_mod() {
    step "Removing the $TITLE mod"
    find_app_dir
    wait_game_closed
    rm -rf "${APP:?}/Mods/$1"
    unregister_mod "$1"
    good "Removed."
}

# The Hydropwnix mods installed now (their names, a line each).
installed_mods() {
    local m
    for m in "${ALL_MODS[@]}"; do
        [ -d "$APP/Mods/${m%%:*}" ] && echo "${m#*:}"
    done
}

# -------------------------------------------------------------------------------- the menu background's files ----
remove_backgrounds() {
    local dir="$APP/MenuBackground"
    [ -d "$dir" ] || return
    if ask_yes_no "Also delete your saved backgrounds ($dir)? Your original files are kept either way."; then
        rm -rf "$dir"
        good "Saved backgrounds deleted."
    else
        say "   Your saved backgrounds are kept (they're back if you install the mod again)."
    fi
}

# ------------------------------------------------------------------------------------ the music player tool ----
user_dir() { # (an XDG user folder: DOCUMENTS, MUSIC, DESKTOP)
    local d=""
    command -v xdg-user-dir >/dev/null 2>&1 && d="$(xdg-user-dir "$1" 2>/dev/null)"
    if [ -z "$d" ] || [ "$d" = "$HOME" ]; then
        case "$1" in DOCUMENTS) d="$HOME/Documents" ;; MUSIC) d="$HOME/Music" ;; DESKTOP) d="$HOME/Desktop" ;; esac
    fi
    echo "$d"
}
MUSIC_TOOL="$(user_dir DOCUMENTS)/Custom Music Player for Project Avalanche"
LAUNCHER_NAME="update-custom-music-ssx.desktop"

install_hint() { # (how to install a package on the usual distributions)
    say "     Debian / Ubuntu / Mint:  sudo apt install $1"
    say "     Fedora:                  sudo dnf install $2"
    say "     Arch / SteamOS:          sudo pacman -S $3"
}

ensure_python() {
    step "Checking for Python 3 (the song updater runs on it)"
    if command -v python3 >/dev/null 2>&1 && python3 -c 'import sys; sys.exit(sys.version_info[0] != 3)' 2>/dev/null; then
        good "Python found: $(command -v python3)"
        return
    fi
    warn "Python 3 isn't installed. Install it, then run Linux/INSTALL.sh again:"
    install_hint python3 python3 python
    fail "Python 3 is needed for the Custom Music Player."
}

ensure_ffmpeg() {
    step "Checking for ffmpeg (needed only for M4A / AAC / WMA / Opus songs)"
    if command -v ffmpeg >/dev/null 2>&1; then good "ffmpeg found."; return; fi
    say "   ffmpeg isn't installed. Without it, only OGG, FLAC, WAV and MP3 songs can be used. To add it later:"
    install_hint ffmpeg ffmpeg ffmpeg
}

install_music_tool() {
    step "Installing the song updater in $MUSIC_TOOL"
    mkdir -p "$MUSIC_TOOL"
    local item name
    for item in "$HERE/music-tool/"*; do
        name="$(basename "$item")"
        [ "$name" = "Update Custom Music.bat" ] && continue
        if [ "$name" = "settings.txt" ] && [ -f "$MUSIC_TOOL/settings.txt" ]; then good "Kept your settings.txt."; continue; fi
        cp -r "$item" "$MUSIC_TOOL/"
    done
    # (the songs folder a Linux path: settings.txt's own is Windows')
    local songs
    songs="$(user_dir MUSIC)/SSX Custom Music"
    if grep -q '%USERPROFILE%' "$MUSIC_TOOL/settings.txt"; then
        sed -i "s|^\([ \t]*songs_folder[ \t]*=\).*|\1 $songs|" "$MUSIC_TOOL/settings.txt"
    else
        songs="$(sed -n 's/^[ \t]*songs_folder[ \t]*=[ \t]*\(.*\)[ \t]*$/\1/p' "$MUSIC_TOOL/settings.txt" | head -n1 | tr -d '\r')"
        songs="${songs/#\~/$HOME}"
    fi
    # (the updater, started on Linux: told where the game's folder in the Wine prefix is)
    cat > "$MUSIC_TOOL/Update Custom Music.sh" <<EOF
#!/usr/bin/env bash
# Puts the songs from your Custom Music folder into Project Avalanche (see README.txt).
cd "\$(dirname "\$0")" || exit 1
export PROJECT_AVALANCHE_HOME="$APP"
python3 update_custom_music.py
echo
read -r -p "Press Enter to close..." _
EOF
    chmod +x "$MUSIC_TOOL/Update Custom Music.sh"
    good "Song updater installed."
    step "Your songs folder"
    mkdir -p "$songs"
    good "Songs folder: $songs"
    # (an app-menu launcher, and the same on the desktop with a link to the songs folder)
    local apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications" desk
    desk="$(user_dir DESKTOP)"
    mkdir -p "$apps"
    cat > "$apps/$LAUNCHER_NAME" <<EOF
[Desktop Entry]
Type=Application
Name=Update Custom Music
Comment=Puts the songs from your Custom Music folder into Project Avalanche
Exec=bash "$MUSIC_TOOL/Update Custom Music.sh"
Path=$MUSIC_TOOL
Terminal=true
Icon=audio-x-generic
Categories=Game;
EOF
    chmod +x "$apps/$LAUNCHER_NAME"
    good "App menu launcher made: 'Update Custom Music'."
    if [ -d "$desk" ]; then
        cp -f "$apps/$LAUNCHER_NAME" "$desk/$LAUNCHER_NAME" && chmod +x "$desk/$LAUNCHER_NAME"
        command -v gio >/dev/null 2>&1 && gio set "$desk/$LAUNCHER_NAME" metadata::trusted true 2>/dev/null
        ln -sfn "$songs" "$desk/SSX Custom Music"
        good "Desktop launcher 'Update Custom Music' and a link to your songs folder made."
    fi
}

run_music_update() {
    step "Running Update Custom Music for the first time (installs the mod and your songs)"
    wait_game_closed
    ( cd "$MUSIC_TOOL" && PROJECT_AVALANCHE_HOME="$APP" python3 update_custom_music.py )
}

remove_music_tool() {
    local apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications" desk
    desk="$(user_dir DESKTOP)"
    rm -f "$apps/$LAUNCHER_NAME" "$desk/$LAUNCHER_NAME"
    [ -L "$desk/SSX Custom Music" ] && rm -f "$desk/SSX Custom Music"
    if [ -d "$MUSIC_TOOL" ] && ask_yes_no "Also delete the song updater folder ($MUSIC_TOOL)? Your songs folder is kept either way."; then
        rm -rf "$MUSIC_TOOL"
        good "Song updater folder deleted."
    fi
}

# ------------------------------------------------------------------------------------------------- the run ----
echo
say "  ============================================================" "$C_CYAN"
if [ "$MODE" = "install" ]; then say "   $TITLE installer - by Hydropwnix" "$C_WHITE"; else say "   $TITLE uninstaller - by Hydropwnix" "$C_WHITE"; fi
say "  ============================================================" "$C_CYAN"

if [ "$MODE" = "install" ]; then
    case "$PACKAGE" in
        ui) install_game_update ;;
        cheatmenu) install_game_update; install_mod "avalanche-menu" ;;
        skipintros) install_game_update; install_mod "skip-intros" ;;
        eventmenus)
            install_game_update
            require_game_data
            # (the test versions' folders, 3D Rider Select and Rider Portraits HD: this mod has them both)
            for old in custom-rider-select rider-portraits; do
                if [ -d "$APP/Mods/$old" ]; then
                    rm -rf "${APP:?}/Mods/$old"; unregister_mod "$old"
                    good "Removed the older $old mod (Custom Event Menus includes it)."
                fi
            done
            install_mod "custom-event-menus"
            ;;
        hiddenmaps) install_game_update; install_mod "hidden-maps" ;;
        enhancedmenus)
            install_game_update
            require_game_data
            # (the mods it's made of, installed on their own before: it has them all, so they're taken out)
            for old in "${IN_ENHANCED_MENUS[@]}"; do
                if [ -d "$APP/Mods/$old" ]; then
                    rm -rf "${APP:?}/Mods/$old"; unregister_mod "$old"
                    good "Removed the separate $old mod (Enhanced Menus includes it)."
                fi
            done
            install_mod "enhanced-menus"
            ;;
        background)
            install_game_update
            install_mod "custom-menu-background"
            step "About videos"
            if is_linux_game_folder "$GAME"; then
                if command -v ffmpeg >/dev/null 2>&1; then
                    good "ffmpeg found: videos work."
                else
                    say "   Pictures work as they are. Videos need ffmpeg; to add it:"
                    install_hint ffmpeg ffmpeg ffmpeg
                fi
            else
                say "   Pictures and AV1 WEBM videos work as they are. Other videos are converted by ffmpeg, which the game"
                say "   looks for on Windows' PATH inside Wine; to use them, convert them to AV1 WEBM yourself first, e.g.:"
                say "     ffmpeg -i video.mp4 -c:v libaom-av1 -crf 32 -b:v 0 -an video.webm"
            fi
            ;;
        music)
            require_game_data
            install_game_update
            ensure_python
            ensure_ffmpeg
            install_music_tool
            run_music_update
            ;;
    esac
    echo
    say "  ============================================================" "$C_GREEN"
    say "   Done! $TITLE is installed." "$C_GREEN"
    case "$PACKAGE" in
        ui) say "   Start Project Avalanche as usual: the fixes are in." "$C_GREEN" ;;
        cheatmenu) say "   Start Project Avalanche and press F1 (or click the left stick) to open the menu." "$C_GREEN" ;;
        background) say "   Start Project Avalanche and press F3 on the main menu to pick your background." "$C_GREEN" ;;
        skipintros) say "   Start Project Avalanche: it opens straight at the main menu." "$C_GREEN" ;;
        eventmenus) say "   Start Project Avalanche and pick an event: the character select shows your riders in 3D." "$C_GREEN" ;;
        hiddenmaps) say "   Start Project Avalanche: Explore -> Rockies -> Test Peak (between Mount Robson and Extinguisher Tower)." "$C_GREEN" ;;
        enhancedmenus)
            say "   Start Project Avalanche: it opens straight at the main menu. Pick an event to see your riders" "$C_GREEN"
            say "   in 3D, and look for the Test Peak in Explore -> Rockies." "$C_GREEN"
            ;;
        music)
            say "   1. Put your songs in your songs folder (the 'SSX Custom Music' link on your desktop opens it)." "$C_GREEN"
            say "   2. Run 'Update Custom Music' (on your desktop and in your app menu)." "$C_GREEN"
            say "   3. Start Project Avalanche and press F2 (or click the right stick)." "$C_GREEN"
            ;;
    esac
    say "  ============================================================" "$C_GREEN"
else
    case "$PACKAGE" in
        ui)
            step "Putting back the original game"
            find_app_dir
            others="$(installed_mods | paste -sd, - | sed 's/,/, /g')"
            if [ -n "$others" ]; then
                warn "These mods are installed and need the game update: $others."
                warn "Putting back the original game makes them stop working until you install one of them again."
                if ask_yes_no "Put back the original game anyway?"; then restore_game; else say "   The game update stays."; fi
            elif ask_yes_no "Put back the original game (your game without Hydropwnix's fixes)?"; then
                restore_game
            else
                say "   The game update stays."
            fi
            ;;
        cheatmenu) uninstall_mod "avalanche-menu" ;;
        skipintros) uninstall_mod "skip-intros" ;;
        eventmenus) uninstall_mod "custom-event-menus" ;;
        hiddenmaps) uninstall_mod "hidden-maps" ;;
        enhancedmenus)
            uninstall_mod "enhanced-menus"
            # (it has Clean UI & Fixes too: the original game offered back, as that package's uninstaller does)
            step "Putting back the original game"
            find_app_dir
            others="$(installed_mods | paste -sd, - | sed 's/,/, /g')"
            if [ -n "$others" ]; then
                warn "These mods are still installed and need the game update: $others."
                warn "Putting back the original game makes them stop working until you install one of them again."
                if ask_yes_no "Put back the original game anyway?"; then restore_game; else say "   The game update stays."; fi
            elif ask_yes_no "Put back the original game (your game without Clean UI & Fixes)?"; then
                restore_game
            else
                say "   The game update stays."
            fi
            ;;
        background) uninstall_mod "custom-menu-background"; remove_backgrounds ;;
        music) uninstall_mod "custom-music"; remove_music_tool ;;
    esac
    if [ "$PACKAGE" != "ui" ] && [ "$PACKAGE" != "enhancedmenus" ]; then
        echo
        say "   The game update (Hydropwnix's fixes) stays installed: other mods may need it."
        get_game_folder
        say "   To put back the original game, run Linux/UNINSTALL.sh from the Clean UI & Fixes package,"
        say "   or in your game folder put $ORIGINAL back as $EXE."
    fi
    echo
    say "   Done: $TITLE is uninstalled." "$C_GREEN"
fi
