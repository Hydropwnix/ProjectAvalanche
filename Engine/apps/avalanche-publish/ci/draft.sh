#!/usr/bin/env bash
# draft.sh STORAGE: the storage release as a draft in the builds repository, which nobody sees until it is published.
#
# GH_TOKEN: writes releases of the builds repository.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need BUILDS_REPOSITORY GH_TOKEN PUBLISH RECORD
storage=$1
"$PUBLISH" check "$storage" --record "$RECORD" --hashes
build=$(list_value "$storage" build) version=$(list_value "$storage" version) commit=$(list_value "$storage" commit)
number "$build"
tag=build-$build
case $(state "$BUILDS_REPOSITORY" "$tag") in
  none) ;;
  # (a run that was started again: its draft is made anew)
  draft) gh release delete "$tag" --repo "$BUILDS_REPOSITORY" --yes ;;
  *) die "$tag is published: a build number is used once" ;;
esac
# (the title names the build for the nightly job, which takes the newest one of its line)
gh release create "$tag" --repo "$BUILDS_REPOSITORY" --draft --latest=false --title "$version.$build" --target main \
  --notes "Files of Project Avalanche $version, build $build, for its launchers. Made from commit $commit."
attach "$BUILDS_REPOSITORY" "$tag" "$storage"
echo "$tag: a draft with $(find "$storage" -maxdepth 1 -type f | wc -l) files"
