#!/usr/bin/env bash
# dev-downloads.sh new BUILD PEOPLE | back BUILD: what people download of the dev channel's build, as a release of its own
# in the builds repository, `downloads-<BUILD>` (the files of dev-files.sh), marked latest: the builds repository's
# latest release is the dev channel's build, a page nobody has to sign in for. Never in the storage release
# `build-<BUILD>`: every step that reads one compares it with the build's storage file for file (common.sh's `holds`).
#
# new: BUILD went public, PEOPLE holds its files. A draft of an earlier try goes; a public one has to hold those files.
# back: the channel went back to BUILD (pull-back.yml); the downloads of every later build go (those builds are
# withdrawn), and BUILD's are the latest again when it has them.
#
# GH_TOKEN: writes releases of the builds repository.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need BUILDS_REPOSITORY GH_TOKEN
way=$1 build=$2
number "$build"
[ "$(state "$BUILDS_REPOSITORY" "build-$build")" = release ] || die "build-$build is not public"
tag=downloads-$build
later=$(gh release list --repo "$BUILDS_REPOSITORY" --limit 1000 --json tagName |
  jq -r --argjson build "$build" \
    '.[].tagName | select(test("^downloads-[1-9][0-9]*$")) | ltrimstr("downloads-") | tonumber | select(. > $build)')

# latest: the downloads of BUILD are the builds repository's latest release
latest() {
  gh release edit "$tag" --repo "$BUILDS_REPOSITORY" --latest
  [ "$(gh api "repos/$BUILDS_REPOSITORY/releases/latest" --jq .tag_name)" = "$tag" ] || die "$tag is not the latest release"
  echo "$tag is the latest release of $BUILDS_REPOSITORY"
}

case $way in
  new)
    people=$3
    # (a build is new to the channel only when it is later than the channel's, whose downloads are the last ones)
    [ -z "$later" ] || die "later builds than $build have downloads: $(tr '\n' ' ' <<< "$later")"
    (cd "$people" && sha256sum --quiet --strict --check SHA256SUMS)
    name=$(gh release view "build-$build" --repo "$BUILDS_REPOSITORY" --json name --jq .name)
    [[ "$name" =~ ^([0-9]+\.[0-9]+\.[0-9]+-dev)\.$build$ ]] || die "build-$build is named \"$name\", no dev build's name"
    version=${BASH_REMATCH[1]}
    case $(state "$BUILDS_REPOSITORY" "$tag") in
      none) ;;
      draft) gh release delete "$tag" --repo "$BUILDS_REPOSITORY" --yes ;;
      release)
        holds "$BUILDS_REPOSITORY" "$tag" "$people"
        latest
        exit 0
        ;;
      *) die "$tag is a pre-release" ;;
    esac
    notes=$(mktemp)
    {
      echo "A dev build: what comes next, before it is a release candidate. The launcher it installs follows the dev"
      echo "channel and keeps a copy of its own of the saves, the settings and the mods (the folder \`Dev\` in the app"
      echo "folder), so the release's files are never changed by it."
      echo
      sed -e "s/@VERSION@/$version/g" -e "s/@BUILD@/$build/g" "$(dirname "${BASH_SOURCE[0]}")/downloads.md"
    } > "$notes"
    gh release create "$tag" --repo "$BUILDS_REPOSITORY" --draft --latest=false --target main \
      --title "$version.$build downloads" --notes-file "$notes"
    rm "$notes"
    attach "$BUILDS_REPOSITORY" "$tag" "$people"
    gh release edit "$tag" --repo "$BUILDS_REPOSITORY" --draft=false --latest=false
    [ "$(state "$BUILDS_REPOSITORY" "$tag")" = release ] || die "$tag is not public"
    latest
    ;;
  back)
    for old in $later; do
      number "$old"
      echo "downloads-$old goes: build $old is withdrawn"
      gh release delete "downloads-$old" --repo "$BUILDS_REPOSITORY" --yes --cleanup-tag
    done
    if [ "$(state "$BUILDS_REPOSITORY" "$tag")" = release ]; then
      latest
    else
      echo "build $build has no downloads"
    fi
    ;;
  *) die "$way is no way of the downloads" ;;
esac
