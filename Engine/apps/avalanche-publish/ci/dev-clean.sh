#!/usr/bin/env bash
# dev-clean.sh: dev builds leave the storage two weeks after they were published, when no channel names them and no patch
# comes from them, and their downloads (dev-downloads.sh) with them; so does a draft the channel went past (a number only
# rises, so nobody can publish it any more).
#
# GH_TOKEN: writes releases of the builds repository.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need BUILDS_REPOSITORY GH_TOKEN PUBLISH RECORD
list=$(mktemp)
gh release list --repo "$BUILDS_REPOSITORY" --limit 1000 --json tagName,publishedAt,isDraft,name > "$list"
old=$("$PUBLISH" old-builds --record "$RECORD" --releases "$list")
for build in $old; do
  number "$build"
  echo "build-$build goes"
  gh release delete "build-$build" --repo "$BUILDS_REPOSITORY" --yes --cleanup-tag
  case $(state "$BUILDS_REPOSITORY" "downloads-$build") in
    none) ;;
    draft) gh release delete "downloads-$build" --repo "$BUILDS_REPOSITORY" --yes ;;
    *) gh release delete "downloads-$build" --repo "$BUILDS_REPOSITORY" --yes --cleanup-tag ;;
  esac
done
drafts=$(jq -r --argjson now "$(dev_build)" \
  '.[] | select(.isDraft and (.name | test("-dev\\.[0-9]+$"))) | .tagName | ltrimstr("build-") | tonumber | select(. < $now)' "$list")
for build in $drafts; do
  number "$build"
  echo "the draft of build $build goes"
  gh release delete "build-$build" --repo "$BUILDS_REPOSITORY" --yes
done
rm "$list"
