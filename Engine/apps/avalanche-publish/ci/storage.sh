#!/usr/bin/env bash
# storage.sh PACKAGES OUT: the packages of one snapshot's run become the build's storage release in the new folder OUT.
#
# PACKAGES holds what the run's jobs left: ProjectAvalanche-linux-x64/…tar.gz, ProjectAvalanche-windows-x64/, and
# passed-*/*.txt, the `sha256sum` lines of the programs whose self-check ended well. The version and the build's number
# are the program's own. GH_TOKEN: reads public releases. COMMIT, CREATED: the snapshot's commit and its time.
# Needs no secret: it runs where the packages of a snapshot were just built.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need BUILDS_REPOSITORY GH_TOKEN PUBLISH RECORD COMMIT CREATED
packages=$1 out=$2
work=$(mktemp -d)
mkdir "$work/linux"
tar -xzf "$packages/ProjectAvalanche-linux-x64/ProjectAvalanche-linux-x64.tar.gz" -C "$work/linux"
of=(--record "$RECORD" --package "linux-x64=$work/linux" --package "windows-x64=$packages/ProjectAvalanche-windows-x64")

# the earlier builds' files the patches are made from: only those, by their names
"$PUBLISH" needed "${of[@]}" > "$work/needed"
objects=()
while read -r build; do
  number "$build"
  patterns=()
  while read -r name; do patterns+=(--pattern "$name"); done < <(awk -v b="$build" '$1 == b { print $2 }' "$work/needed")
  echo "build $build: $((${#patterns[@]} / 2)) files"
  gh release download "build-$build" --repo "$BUILDS_REPOSITORY" --dir "$work/$build" "${patterns[@]}"
  objects+=(--objects "$work/$build")
done < <(cut -d' ' -f1 "$work/needed" | sort -un)

passed=()
for file in "$packages"/passed-*/*.txt; do passed+=(--self-checked "$file"); done
"$PUBLISH" build "${of[@]}" "${objects[@]}" "${passed[@]}" --commit "$COMMIT" --created "$CREATED" \
  --memory "${MEMORY_GB:-12}" --jobs "${JOBS:-4}" --out "$out"
rm -r "$work"
