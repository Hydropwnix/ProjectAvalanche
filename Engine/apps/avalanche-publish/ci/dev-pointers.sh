#!/usr/bin/env bash
# dev-pointers.sh WAY BUILD OUT: the dev channel's next pointers in the new folder OUT, not signed yet.
#
# GH_TOKEN: reads the builds repository, drafts too.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need BUILDS_REPOSITORY GH_TOKEN PUBLISH RECORD
way=$1 build=$2 out=$3
number "$build"
of=(--record "$RECORD" --channel dev --out "$out")
case $way in
  renew) "$PUBLISH" pointer "${of[@]}" --renew ;;
  back) "$PUBLISH" pointer "${of[@]}" --build "$build" --withdraw ;;
  new)
    work=$(mktemp -d)
    fetch "$BUILDS_REPOSITORY" "build-$build" "$work/storage"
    "$PUBLISH" check "$work/storage" --record "$RECORD" --hashes
    "$PUBLISH" pointer "${of[@]}" --storage "$work/storage"
    rm -r "$work"
    ;;
  *) die "$way: no way" ;;
esac
