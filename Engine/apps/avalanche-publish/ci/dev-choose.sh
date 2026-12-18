#!/usr/bin/env bash
# dev-choose.sh: what the dev channel gets now.
#
# WANTED: a build's number, or empty for the newest dev build. WITHDRAW=true: the channel goes back to WANTED, and every
# later build of it is withdrawn. GH_TOKEN: sees the drafts of the builds repository.
# Answers `way` (new, back, renew, nothing) and `build`.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need BUILDS_REPOSITORY GH_TOKEN PUBLISH RECORD
wanted=${WANTED:-} withdraw=${WITHDRAW:-false}
newest=$(gh release list --repo "$BUILDS_REPOSITORY" --limit 200 --json tagName,name |
  jq -r '[.[] | select(.name | test("^[0-9]+\\.[0-9]+\\.[0-9]+-dev\\.[0-9]+$")) | .tagName | ltrimstr("build-") | tonumber] | max // 0')
now=$(dev_build)
if [ "$withdraw" = true ]; then
  [ -n "$wanted" ] || die "a way back names the build it goes back to"
  number "$wanted"
  way=back build=$wanted
elif [ -n "$wanted" ]; then
  number "$wanted"
  [ "$wanted" -gt "$now" ] || die "build $wanted is not later than the channel's build $now (a way back withdraws: pull-back)"
  way=new build=$wanted
elif [ "$newest" -gt "$now" ]; then
  way=new build=$newest
elif [ "$now" -gt 0 ] && [ "$("$PUBLISH" status --record "$RECORD" --channel dev)" = due ]; then
  way=renew build=$now
else
  way=nothing build=$now
fi
echo "the dev channel has build $now, the newest dev build is $newest: $way, $build"
answer way "$way"
answer build "$build"
