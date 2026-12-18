#!/usr/bin/env bash
# pull-back.sh TAG: "latest" goes back to the release TAG (the launchers of 0.4 and the download page follow it). The
# players of 0.5 and later go back by the pointer, which a person signs.
#
# GH_TOKEN: writes releases of SOURCE_REPOSITORY.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need SOURCE_REPOSITORY GH_TOKEN
good=$1
[[ "$good" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "$good is no release's tag"
[ "$(state "$SOURCE_REPOSITORY" "$good")" = release ] || die "$good is no public release"
bad=$(gh api "repos/$SOURCE_REPOSITORY/releases/latest" --jq .tag_name)
[ "$bad" != "$good" ] || die "$good is the latest release already"
[ "$(printf '%s\n' "$bad" "$good" | sort -V | tail -n 1)" = "$bad" ] || die "$good is later than $bad: that is a promotion"
gh release edit "$good" --repo "$SOURCE_REPOSITORY" --latest
gh release edit "$bad" --repo "$SOURCE_REPOSITORY" --title "${bad#v} (withdrawn: take ${good#v})"
[ "$(gh api "repos/$SOURCE_REPOSITORY/releases/latest" --jq .tag_name)" = "$good" ] || die "$good is not the latest release"
echo "latest is $good, and $bad is marked. Now sign the way back: ci/to-sign.sh release <build of ${good#v}> --withdraw"
