#!/usr/bin/env bash
# dev-files.sh BUILD PACKAGES STORAGE OUT: the files for people of a dev build that went public, in the new folder OUT:
# a candidate's (people.sh), from the packages of the build's snapshot run. That run's STORAGE has to be what the public
# storage release `build-<BUILD>` holds, file for file, and people.sh refuses a file that is not the build's.
#
# GH_TOKEN: reads releases of BUILDS_REPOSITORY. Needs no secret.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need BUILDS_REPOSITORY GH_TOKEN PUBLISH
build=$1 packages=$2 storage=$3 out=$4
number "$build"
[ "$(state "$BUILDS_REPOSITORY" "build-$build")" = release ] || die "build-$build is not public"
[ "$(list_value "$storage" build)" = "$build" ] || die "the run's storage is another build's than $build"
holds "$BUILDS_REPOSITORY" "build-$build" "$storage"
"$(dirname "${BASH_SOURCE[0]}")/people.sh" "$packages" "$storage" "$out"
