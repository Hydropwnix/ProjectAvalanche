#!/usr/bin/env bash
# go-up.sh DOCUMENTS: on the maintainer's own computer, the signed documents go up: checked, into the record, pushed to the
# builds repository and copied to the first address.
#
# RECORD: a clone of the builds repository that may push. FIRST_ADDRESS_FOLDER: user@host:/folder/ the first address serves.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need BUILDS_REPOSITORY PUBLISH RECORD FIRST_ADDRESS_FOLDER
documents=$1
git -C "$RECORD" pull --quiet --ff-only origin main
said=
for pointer in "$documents"/*-x64.json; do
  [ -f "$pointer" ] || continue
  build=$(jq -r .build "$pointer") said="$said ${pointer##*/}"
  number "$build"
  [ "$(state "$BUILDS_REPOSITORY" "build-$build")" = release ] || die "build-$build is not public yet"
done
"$PUBLISH" take "$documents" --record "$RECORD"
keep_record "Signed:${said:- keys.json}"
# (each file is put in place whole)
rsync --archive --no-owner --no-group --delay-updates "$RECORD/v1" "$FIRST_ADDRESS_FOLDER"
echo "up:${said:- keys.json}"
