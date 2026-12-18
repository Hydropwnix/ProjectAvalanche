#!/usr/bin/env bash
# inno.sh DIR: Inno Setup 7.1.1, the compiler build.py needs, installed for this user alone into the new folder DIR.
#
# Its installer comes from the project's own release page and is run only with this SHA-256; INNO_INSTALLER names a
# copy of it that is already here instead (a computer without network). On Windows in Git's bash (GitHub's runner, the
# job "setup" of build.yml); elsewhere RUN names what starts a Windows program (Wine with a prefix of its own), and DIR
# is a folder of this system, which Wine sees on its drive Z:.
set -euo pipefail
VERSION=7.1.1
URL=https://github.com/jrsoftware/issrc/releases/download/is-7_1_1/innosetup-7.1.1-x64.exe
SHA256=8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0

[ $# -eq 1 ] || { echo "inno.sh DIR" >&2; exit 2; }
dir=$1
if [ -e "$dir" ]; then echo "$dir is there already" >&2; exit 1; fi
read -r -a run <<< "${RUN:-}"
# a path of this system as the installer reads it
windows() {
  if command -v cygpath > /dev/null; then
    cygpath -w "$1"
  else
    local absolute
    absolute=$(realpath -m "$1")
    echo "Z:${absolute//\//\\}"
  fi
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
installer=$work/innosetup-$VERSION-x64.exe
# (checked where it runs from: a copy of ours, not the file that was named)
if [ -n "${INNO_INSTALLER:-}" ]; then
  cp "$INNO_INSTALLER" "$installer"
else
  curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 --retry 3 --output "$installer" "$URL"
fi
(cd "$work" && echo "$SHA256  innosetup-$VERSION-x64.exe" | sha256sum --check --strict)

# silently, for this user, without a start menu entry, a restart or a program started at the end (Git's bash would
# take the switches for paths and rewrite them: MSYS_NO_PATHCONV)
log=$work/install.log
if ! MSYS_NO_PATHCONV=1 "${run[@]}" "$installer" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /CURRENTUSER /NOICONS \
  "/DIR=$(windows "$dir")" "/LOG=$(windows "$log")"; then
  echo "Inno Setup's installer failed; its log:" >&2
  cat "$log" >&2 || true
  exit 1
fi
for file in ISCC.exe ISCmplr.dll Setup.e64; do
  if [ ! -f "$dir/$file" ]; then
    echo "Inno Setup's installer left no $file in $dir; its log:" >&2
    cat "$log" >&2 || true
    exit 1
  fi
done
echo "Inno Setup $VERSION in $dir"
