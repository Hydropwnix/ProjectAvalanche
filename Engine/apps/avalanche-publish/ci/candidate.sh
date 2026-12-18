#!/usr/bin/env bash
# candidate.sh FILES STORAGE: a build becomes a release candidate: its storage release is published, and a pre-release of
# the source repository gets the files for people. The pointer that brings it to the testers is signed by a person.
#
# COMMIT: the snapshot's. GH_TOKEN: writes releases of SOURCE_REPOSITORY. BUILDS_TOKEN: writes the builds repository's.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need SOURCE_REPOSITORY BUILDS_REPOSITORY GH_TOKEN BUILDS_TOKEN PUBLISH RECORD COMMIT
files=$1 storage=$2
(cd "$files" && sha256sum --quiet --strict --check SHA256SUMS)
"$PUBLISH" check "$storage" --record "$RECORD" --hashes
build=$(list_value "$storage" build) version=$(list_value "$storage" version)
number "$build"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "$version is no version of a release"
[ "$(list_value "$storage" commit)" = "$COMMIT" ] || die "build $build is of another commit"
[ "$(state "$SOURCE_REPOSITORY" "v$version")" = none ] || die "v$version is released: take the next version"

tag=build-$build
builds() { GH_TOKEN=$BUILDS_TOKEN "$@"; }
case $(builds state "$BUILDS_REPOSITORY" "$tag") in
  draft)
    builds holds "$BUILDS_REPOSITORY" "$tag" "$storage"
    builds gh release edit "$tag" --repo "$BUILDS_REPOSITORY" --draft=false --latest=false
    ;;
  release) builds holds "$BUILDS_REPOSITORY" "$tag" "$storage" ;;
  *) die "$tag is no release of $BUILDS_REPOSITORY" ;;
esac

# (the same build's candidate: a run that was started again, or a mistake; its build list is the same bytes)
list=sha256:$(sha256sum < "$files/ProjectAvalanche-linux-x64.json" | cut -d' ' -f1)
name=
for tag in $(gh release list --repo "$SOURCE_REPOSITORY" --limit 1000 --json tagName |
  jq -r --arg of "v$version-rc." '.[].tagName | select(startswith($of))'); do
  digests=$(gh release view "$tag" --repo "$SOURCE_REPOSITORY" --json assets --jq '.assets[].digest')
  if grep -qxF "$list" <<< "$digests"; then
    [ "$(state "$SOURCE_REPOSITORY" "$tag")" = draft ] || die "build $build is $tag already"
    gh release delete "$tag" --repo "$SOURCE_REPOSITORY" --yes
    name=$tag
  fi
done
last=$(gh release list --repo "$SOURCE_REPOSITORY" --limit 1000 --json tagName |
  jq -r --arg of "v$version-rc." '[.[].tagName | select(startswith($of)) | ltrimstr($of) | tonumber] | max // 0')
name=${name:-v$version-rc.$((last + 1))}
notes=$(mktemp)
sed -e "s/@VERSION@/$version/g" -e "s/@BUILD@/$build/g" "$(dirname "${BASH_SOURCE[0]}")/downloads.md" > "$notes"
gh release create "$name" --repo "$SOURCE_REPOSITORY" --draft --prerelease --latest=false --target "$COMMIT" \
  --title "$version release candidate ${name##*.}" --notes-file "$notes"
rm "$notes"
attach "$SOURCE_REPOSITORY" "$name" "$files"
gh release edit "$name" --repo "$SOURCE_REPOSITORY" --draft=false --prerelease --latest=false
[ "$(state "$SOURCE_REPOSITORY" "$name")" = prerelease ] || die "$name is not public"
echo "$name is build $build. Now sign its pointers: ci/to-sign.sh candidate $build"
answer tag "$name"
