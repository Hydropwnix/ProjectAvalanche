#!/usr/bin/env bash
# snapshot.sh BUILD: the snapshot commit of a build on this branch, and the run that built it.
#
# GH_TOKEN: reads the runs of SOURCE_REPOSITORY, whose checkout with its history is the current folder.
# Answers `commit` and `run`.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need SOURCE_REPOSITORY GH_TOKEN
number "$1"
# (a commit GitHub made is a merged pull request's, whatever its title; awk reads to the end, so that git is not cut off)
commit=$(git log --format='%H %ce %s' HEAD | awk -v wanted="$1:" \
  '!found && $2 != "noreply@github.com" && $3 == "Snapshot" && $4 == "build" && $5 == wanted { print $1; found = 1 }')
[ -n "$commit" ] || die "no commit \"Snapshot build $1: …\" on this branch"
runs="repos/$SOURCE_REPOSITORY/actions/workflows/build.yml/runs?head_sha=$commit&event=push&status=success&per_page=1"
run=$(gh api "$runs" --jq '.workflow_runs[0].id // empty')
[ -n "$run" ] || die "the snapshot of build $1, $commit, has no run that ended green"
echo "build $1 is commit $commit, run $run"
answer commit "$commit"
answer run "$run"
