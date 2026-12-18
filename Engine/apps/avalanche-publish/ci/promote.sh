#!/usr/bin/env bash
# promote.sh CANDIDATE: the release is the candidate: the same commit, the same files byte for byte, and "latest". Nothing
# is built, and no file comes from anywhere else. The pointer that brings it to the players is signed by a person.
#
# CANDIDATE: a tag as v0.5.0-rc.2, the newest of its version. GH_TOKEN: writes releases of SOURCE_REPOSITORY; the builds
# repository is only read. RECORD: a checkout of it.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need SOURCE_REPOSITORY BUILDS_REPOSITORY GH_TOKEN PUBLISH RECORD
candidate=$1
[[ "$candidate" =~ ^v([0-9]+\.[0-9]+\.[0-9]+)-rc\.([1-9][0-9]*)$ ]] || die "$candidate is no candidate's tag"
version=${BASH_REMATCH[1]} name=v${BASH_REMATCH[1]}
[ "$(state "$SOURCE_REPOSITORY" "$candidate")" = prerelease ] || die "$candidate is no public pre-release"
newest=$(gh release list --repo "$SOURCE_REPOSITORY" --limit 1000 --json tagName,isDraft |
  jq -r --arg of "$name-rc." '[.[] | select(.isDraft | not) | .tagName | select(startswith($of)) | ltrimstr($of) | tonumber] | max')
[ "$candidate" = "$name-rc.$newest" ] || die "$name-rc.$newest is newer than $candidate"
before=$(gh api "repos/$SOURCE_REPOSITORY/releases/latest" --jq .tag_name)
[ "$(printf '%s\n' "$before" "$name" | sort -V | tail -n 1)" = "$name" ] && [ "$before" != "$name" ] ||
  die "$name is not later than $before, the latest release (a way back is pull-back)"

work=$(mktemp -d)
fetch "$SOURCE_REPOSITORY" "$candidate" "$work/files"
(cd "$work/files" && sha256sum --quiet --strict --check SHA256SUMS)
[ "$(cd "$work/files" && find . -type f ! -name SHA256SUMS | wc -l)" = "$(wc -l < "$work/files/SHA256SUMS")" ] ||
  die "$candidate has files that SHA256SUMS does not name"
commit=$(gh api "repos/$SOURCE_REPOSITORY/commits/$candidate" --jq .sha)

# the build behind it: stored whole, public, of this commit and version, and the one the testers had
mkdir "$work/lists"
for system in linux-x64 windows-x64; do
  list=$work/files/ProjectAvalanche-$system.json
  cp "$list" "$work/lists/$(sha256sum < "$list" | cut -d' ' -f1).json"
done
build=$(list_value "$work/lists" build)
number "$build"
[ "$(list_value "$work/lists" version)" = "$version" ] || die "build $build is of another version"
[ "$(list_value "$work/lists" commit)" = "$commit" ] || die "build $build is of another commit than $candidate"
[ "$(state "$BUILDS_REPOSITORY" "build-$build")" = release ] || die "build-$build is not public"
fetch "$BUILDS_REPOSITORY" "build-$build" "$work/storage"
for list in "$work"/lists/*.json; do cmp "$list" "$work/storage/${list##*/}"; done
"$PUBLISH" check "$work/storage" --record "$RECORD" --hashes
tested=$(tail -n +5 "$RECORD/v1/candidate/linux-x64.signed" | jq -r '"\(.build) \(.version)"')
if [ "${tested% *}" != "$build" ]; then
  # (a hotfix while a later version is the candidate: named testers had it from its page)
  [ "${tested#* }" != "$version" ] && [ "$(printf '%s\n' "${tested#* }" "$version" | sort -V | tail -n 1)" = "${tested#* }" ] ||
    die "the candidate channel has build ${tested% *}, not $build"
fi

case $(state "$SOURCE_REPOSITORY" "$name") in
  none) ;;
  # (a run that was started again)
  draft) gh release delete "$name" --repo "$SOURCE_REPOSITORY" --yes ;;
  *) die "$name is released" ;;
esac
gh release view "$candidate" --repo "$SOURCE_REPOSITORY" --json body --jq .body > "$work/notes"
gh release create "$name" --repo "$SOURCE_REPOSITORY" --draft --latest=false --target "$commit" --title "$version" \
  --notes-file "$work/notes"
attach "$SOURCE_REPOSITORY" "$name" "$work/files"
gh release edit "$name" --repo "$SOURCE_REPOSITORY" --draft=false --prerelease=false --latest
[ "$(gh api "repos/$SOURCE_REPOSITORY/releases/latest" --jq .tag_name)" = "$name" ] || die "$name is not the latest release"
[ "$(gh api "repos/$SOURCE_REPOSITORY/commits/$name" --jq .sha)" = "$commit" ] || die "$name is on another commit"
holds "$SOURCE_REPOSITORY" "$name" "$work/files"
rm -r "$work"
echo "$name has the files of $candidate, build $build. Now sign its pointers: ci/to-sign.sh release $build"
