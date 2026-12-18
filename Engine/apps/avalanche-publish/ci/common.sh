# What the scripts of the publishing workflows share. Sourced, never run.
#
# In the environment of every script:
#   BUILDS_REPOSITORY   owner/name of the repository with the storage releases and the signed files
#   GH_TOKEN            what `gh` is allowed to do; each script names what it needs
#   PUBLISH             the publisher's program
#   RECORD              a checkout of the builds repository

set -euo pipefail
export GH_PROMPT_DISABLED=1

die() {
  echo "refused: $*" >&2
  exit 1
}

# need NAME…: each a variable that is set and not empty
need() {
  local name
  for name in "$@"; do
    [ -n "${!name:-}" ] || die "$name is not set"
  done
}

# number TEXT: a build number, and nothing else (it goes into names and commands)
number() {
  [[ "$1" =~ ^[1-9][0-9]{0,4}$ ]] || die "$1 is no build number"
}

# answer NAME VALUE: an output of the workflow's step
answer() {
  [[ "$2" != *$'\n'* ]] || die "$1: more than one line"
  echo "$1=$2" >> "${GITHUB_OUTPUT:-/dev/stdout}"
}

# state REPOSITORY TAG: draft, prerelease, release or none
state() {
  local said
  if ! said=$(gh release view "$2" --repo "$1" --json isDraft,isPrerelease 2>&1); then
    [[ "$said" == *"release not found"* ]] || die "$1, $2: $said"
    echo none
    return
  fi
  jq -r 'if .isDraft then "draft" elif .isPrerelease then "prerelease" else "release" end' <<< "$said"
}

# fetch REPOSITORY TAG FOLDER: every file of a release into a new folder, each compared with the digest GitHub has of it
fetch() {
  mkdir "$3"
  gh release download "$2" --repo "$1" --dir "$3"
  holds "$1" "$2" "$3"
}

# holds REPOSITORY TAG FOLDER: the release has exactly the files of the folder: names, sizes and digests
holds() {
  diff <(gh release view "$2" --repo "$1" --json assets --jq '.assets[] | "\(.digest) \(.size) \(.name)"' | sort) \
    <(cd "$3" && find . -maxdepth 1 -type f -printf '%f\n' | while IFS= read -r name; do
      echo "sha256:$(sha256sum < "$name" | cut -d' ' -f1) $(stat -c %s "$name") $name"
    done | sort) || die "$1, $2: other files than expected (above: < on GitHub, > here)"
}

# attach REPOSITORY TAG FOLDER: every file of the folder to a draft, a few at a time and again when one fails
attach() {
  local try
  for try in 1 2 3; do
    if (cd "$3" && find . -maxdepth 1 -type f -printf '%f\0' | sort -z |
      xargs -0 -n 20 gh release upload "$2" --repo "$1" --clobber --); then
      holds "$1" "$2" "$3"
      return
    fi
    echo "attempt $try failed" >&2
    sleep "$((try * ${RETRY_SECONDS:-10}))"
  done
  die "$1, $2: the files could not be uploaded"
}

# list_value STORAGE MEMBER: a member of the build lists, the same in both
list_value() {
  jq -r --arg member "$2" '.[$member]' "$1"/*.json | sort -u |
    { mapfile -t all; [ "${#all[@]}" = 1 ] || die "$2: not one value in the build lists"; echo "${all[0]}"; }
}

# dev_build: the build the dev channel has, 0 when it has none (a signed file is four lines and the document)
dev_build() {
  local file=$RECORD/v1/dev/linux-x64.signed
  if [ -f "$file" ]; then tail -n +5 "$file" | jq -r .build; else echo 0; fi
}

# keep_record MESSAGE: what changed in the record, committed and pushed to the builds repository
keep_record() {
  git -C "$RECORD" add --all -- v1 record
  if git -C "$RECORD" diff --cached --quiet; then die "the record did not change"; fi
  git -C "$RECORD" -c user.name="${RECORD_NAME:-Project Avalanche builds}" \
    -c user.email="${RECORD_EMAIL:-builds@users.noreply.github.com}" commit --quiet --message "$1"
  git -C "$RECORD" push --quiet origin HEAD:main
}
