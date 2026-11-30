#!/usr/bin/env bash
# Uninstalls Custom Menu Background (Linux: the Linux version of Project Avalanche, or the Windows version through Wine or Proton). Run it in a terminal:
#   ./UNINSTALL.sh        (or:  bash UNINSTALL.sh)
cd "$(dirname "$0")/.." || exit 1
# (started from a file manager without a terminal: opened in one)
if [ ! -t 0 ] && [ -z "${HYDROPWNIX_IN_TERMINAL:-}" ]; then
    export HYDROPWNIX_IN_TERMINAL=1
    for t in x-terminal-emulator gnome-terminal konsole xfce4-terminal mate-terminal lxterminal kitty alacritty xterm; do
        if command -v "$t" >/dev/null 2>&1; then
            case "$t" in
                gnome-terminal) exec "$t" -- bash "$PWD/Linux/UNINSTALL.sh" ;;
                *) exec "$t" -e bash "$PWD/Linux/UNINSTALL.sh" ;;
            esac
        fi
    done
fi
bash "_installer/installer.sh" background uninstall
status=$?
echo
read -r -p "Press Enter to close..." _
exit $status
