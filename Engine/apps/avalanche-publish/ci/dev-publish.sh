#!/usr/bin/env bash
# dev-publish.sh BUILD DOCUMENTS: the build's files are public, then the signed pointers go up.
#
# GH_TOKEN: writes the builds repository; RECORD is a checkout that may push to it.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need BUILDS_REPOSITORY GH_TOKEN PUBLISH RECORD
build=$1 documents=$2
number "$build"
case $(state "$BUILDS_REPOSITORY" "build-$build") in
  draft) gh release edit "build-$build" --repo "$BUILDS_REPOSITORY" --draft=false --latest=false ;;
  release) ;;
  *) die "build-$build is no release of $BUILDS_REPOSITORY" ;;
esac
[ "$(state "$BUILDS_REPOSITORY" "build-$build")" = release ] || die "build-$build is not public"
"$PUBLISH" take "$documents" --record "$RECORD"
keep_record "dev: build $build"
