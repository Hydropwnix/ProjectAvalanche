#!/usr/bin/env bash
# people.sh PACKAGES STORAGE OUT: what people find on a release page, in the new folder OUT, from the packages of the
# snapshot's run. Every archive's files are compared with the build lists in STORAGE, and nothing is built here.
#
# Needs no secret and no network.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need PUBLISH
packages=$1 storage=$2 out=$(realpath -m "$3")
work=$(mktemp -d)
mkdir "$out" "$work/linux"
windows=$packages/ProjectAvalanche-windows-x64
tar -xzf "$packages/ProjectAvalanche-linux-x64/ProjectAvalanche-linux-x64.tar.gz" -C "$work/linux"
for system in linux-x64 windows-x64; do
  if [ $system = linux-x64 ]; then from=$work/linux; else from=$windows; fi
  # (refused when one file is another than the build's)
  "$PUBLISH" folder "$storage" --package "$system=$from" --out "$work/finished-$system"
  cp "$work/finished-$system/update/installed.json" "$out/ProjectAvalanche-$system.json"
done
# Windows: the portable folder as the launcher keeps it, and flat for the launchers of 0.4, which know nothing else
(cd "$work/finished-windows-x64" && zip -q -X -r "$out/ProjectAvalanche-windows-x64.zip" .)
tar -C "$windows" -czf "$out/ProjectAvalanche-windows-x64.tar.gz" .
cp "$packages/ProjectAvalanche-linux-x64/ProjectAvalanche-linux-x64.tar.gz" "$out/"
(cd "$packages/ProjectAvalanche-server-windows-x64" && zip -q -X -r "$out/ProjectAvalanche-server-windows-x64.zip" .)
cp "$packages/ProjectAvalanche-server-linux-x64/ProjectAvalanche-server-linux-x64.tar.gz" "$out/"
setup=$packages/ProjectAvalanche-setup-windows-x64/ProjectAvalanche-windows-x64-setup.exe
if [ -f "$setup" ]; then cp "$setup" "$out/"; else echo "this run made no Setup"; fi
(cd "$out" && sha256sum -- * > "$work/SHA256SUMS" && mv "$work/SHA256SUMS" .)
rm -r "$work"
cat "$out/SHA256SUMS"
