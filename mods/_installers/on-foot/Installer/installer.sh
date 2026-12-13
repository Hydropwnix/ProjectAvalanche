#!/usr/bin/env bash
# Installer for On-foot, a Project Avalanche mod by Hydropwnix, on Linux: the Windows version of Project Avalanche run
# through Wine or Proton (the Linux version too, when the package has "Game Update/linux/avalanche-game").
# Started by Linux/INSTALL.sh and Linux/UNINSTALL.sh:  installer.sh install|uninstall

set -u

MODE="${1:-install}"
TITLE="On-foot"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PACKAGE="$(dirname "$HERE")"
# The official Project Avalanche build the game update is made from (v0.4.3).
BASE_BUILD="f51e61f225d80ae09f1a583b1534fb995aca9122"
BASE_VERSION="v0.4.3"
# This game update's own number (newer updates have bigger numbers): an older package never replaces a newer one.
UPDATE_NUMBER=20261221
STAMP_NAME="hydropwnix-game-update.txt"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/hydropwnix-ssx-mods"
REMEMBER="$CONFIG_DIR/game-folder.txt"

# Every Hydropwnix mod folder (in Project Avalanche's Mods folder) and the package it comes from.
ALL_MODS=("avalanche-menu:Cheat Menu" "custom-music:Custom Music Player" "custom-menu-background:Custom Menu Background"
          "skip-intros:Skip Intros" "custom-event-menus:Custom Event Menus" "hidden-maps:Hidden Maps"
          "hd-icons:HD Icons" "enhanced-menus:Enhanced Menus" "on-foot:On-foot")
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
    say "       See IF SOMETHING GOES WRONG in README.txt." "$C_RED"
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
    package_root="$PACKAGE"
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
    package_root="$PACKAGE"
    while IFS= read -r r; do
        [ -d "$r" ] || continue
        while IFS= read -r f; do
            f="$(dirname "$f")"
            case "$f" in "$package_root"*|*/"Game Update"*|*/deps|*/target/*|*/Trash/*) continue ;; esac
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
        EXE="avalanche-game"; ORIGINAL="avalanche-game.original"; UPDATE_SRC="$PACKAGE/Game Update/linux/avalanche-game"
    else
        EXE="avalanche-game.exe"; ORIGINAL="avalanche-game.original.exe"; UPDATE_SRC="$PACKAGE/Game Update/avalanche-game.exe"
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
    step "Installing the game update (Project Avalanche $BASE_VERSION with On-foot and Enhanced Menus)"
    wait_game_closed
    local src="$UPDATE_SRC" dst="$GAME/$EXE"
    local backup="$GAME/$ORIGINAL" stamp="$GAME/$STAMP_NAME" ours="$GAME/hydropwnix-game-update.hash"
    local readme="$GAME/README.txt"
    [ -f "$src" ] || fail "This package has no game update for the $(game_kind "$GAME") ($src is missing).
       Run the Windows version of Project Avalanche through Wine or Proton (Steam: add it as a non-Steam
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
        warn "Installing it anyway swaps the game for $BASE_VERSION with the mods' changes (your save and settings are kept)."
        ask_yes_no "Install it anyway?" || fail "Stopped: nothing was changed."
    fi
    # The game there now is kept as the original, unless one is kept already. When it isn't the update installed last
    # (the launcher updated the game, say), both are kept: the older one with .old in its name.
    local last_ours=""
    [ -f "$ours" ] && last_ours="$(tr -d '\r\n ' < "$ours")"
    if [ -f "$backup" ] && [ -n "$last_ours" ] && [ "$(sha "$dst")" != "$last_ours" ]; then
        mv -f "$backup" "${backup/.original/.original.old}" || fail "Couldn't keep the older original game."
    fi
    if [ ! -f "$backup" ]; then
        cp -f "$dst" "$backup" || fail "Couldn't save your game as $backup."
        good "Your game as it was saved as $ORIGINAL (the uninstaller can put it back)."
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
    cp -r "$PACKAGE/Mod/$1" "$dst" || fail "Couldn't copy the mod into $APP/Mods."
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


# --------------------------------------------------------------------------------------------------- start ----
echo
say "  ============================================================" "$C_CYAN"
say "   $TITLE for Project Avalanche $BASE_VERSION, by Hydropwnix ($MODE)" "$C_CYAN"
say "  ============================================================" "$C_CYAN"
case "$MODE" in
    install)
        require_game_data
        install_game_update
        install_mod "on-foot"
        echo
        say "  ============================================================" "$C_GREEN"
        say "   Done! $TITLE is installed. Start Project Avalanche, stop on a" "$C_GREEN"
        say "   slope and press Y or Triangle (keyboard: B) to get off your board." "$C_GREEN"
        say "  ============================================================" "$C_GREEN"
        ;;
    uninstall)
        uninstall_mod "on-foot"
        step "Putting back the game you had before"
        others="$(installed_mods | paste -sd, - | sed 's/,/, /g')"
        [ -n "$others" ] && warn "These mods are installed and may need the game update: $others."
        if ask_yes_no "Put back the game as it was before the game update?"; then
            restore_game
        else
            say "   The game update stays: it plays as always with the mod off."
        fi
        echo
        say "   Done: $TITLE is uninstalled." "$C_GREEN"
        ;;
    *) echo "Usage: installer.sh install|uninstall" >&2; exit 2 ;;
esac
