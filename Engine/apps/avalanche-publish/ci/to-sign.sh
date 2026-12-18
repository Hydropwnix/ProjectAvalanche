#!/usr/bin/env bash
# to-sign.sh CHANNEL BUILD [OPTION…]: on the maintainer's own computer, the next pointers of `release` or `candidate` to a
# build: written, compared with what GitHub's machines attested, and said in plain words with the lines to sign them.
#
# Options go to `avalanche-publish pointer`: --withdraw (a way back), --label, --notes <file>, --page. A new build's
# Windows pointers name its Setup: the file of the build's candidate release, as GitHub's machines attested it there; a
# build published before keeps the Setup its pointers named.
# RECORD: a clone of the builds repository. DOCUMENTS: the folder for the documents, a new one. GH_TOKEN is not needed:
# `gh` is logged in. No key is asked for, and nothing is published.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need SOURCE_REPOSITORY BUILDS_REPOSITORY PUBLISH RECORD DOCUMENTS
channel=$1 build=$2
shift 2
[[ "$channel" = release || "$channel" = candidate ]] || die "the dev channel is signed by its workflow"
number "$build"
git -C "$RECORD" pull --quiet --ff-only origin main
of=(--record "$RECORD" --channel "$channel" --out "$DOCUMENTS" "$@")
attested=()
if [ -f "$RECORD/record/lists/$build-linux-x64.json" ]; then
  # (its files were compared when it was published first)
  "$PUBLISH" pointer "${of[@]}" --build "$build"
else
  work=$(mktemp -d)
  trap 'rm -r "$work"' EXIT
  fetch "$BUILDS_REPOSITORY" "build-$build" "$work/storage"
  "$PUBLISH" check "$work/storage" --record "$RECORD" --hashes
  # (the candidate's release is the one whose files hold this build's two lists)
  version=$(list_value "$work/storage" version)
  lists=$(cd "$work/storage" && for list in *.json; do echo "sha256:$(sha256sum < "$list" | cut -d' ' -f1)"; done)
  candidate=
  for tag in $(gh release list --repo "$SOURCE_REPOSITORY" --limit 1000 --json tagName |
    jq -r --arg of "v$version-rc." '.[].tagName | select(startswith($of))'); do
    digests=$(gh release view "$tag" --repo "$SOURCE_REPOSITORY" --json assets --jq '.assets[].digest')
    if grep -qxF -f <(echo "$lists") <<< "$digests"; then candidate=$tag; fi
  done
  [ -n "$candidate" ] || die "no candidate release of $SOURCE_REPOSITORY has build $build's files: make it first"
  setup=ProjectAvalanche-windows-x64-setup.exe
  mkdir "$work/setup"
  gh release download "$candidate" --repo "$SOURCE_REPOSITORY" --pattern "$setup" --dir "$work/setup"
  gh attestation verify "$work/setup/$setup" --repo "$SOURCE_REPOSITORY" \
    --signer-workflow "$SOURCE_REPOSITORY/.github/workflows/candidate.yml" --deny-self-hosted-runners --format json \
    > /dev/null
  "$PUBLISH" pointer "${of[@]}" --storage "$work/storage" --setup "$work/setup/$setup"
  for system in linux-x64 windows-x64; do
    # (one attestation names every file of a package: one of them is asked about)
    "$PUBLISH" unpack "$work/storage" --platform "$system" --out "$work/$system"
    gh attestation verify "$work/$system" --repo "$SOURCE_REPOSITORY" \
      --signer-workflow "$SOURCE_REPOSITORY/.github/workflows/build.yml" --deny-self-hosted-runners --format json \
      > "$work/$system.json"
    attested+=(--attested "$work/$system.json")
  done
fi
"$PUBLISH" show "$DOCUMENTS" --record "$RECORD" "${attested[@]}"
echo "Then, when the build's files are public: ci/go-up.sh $DOCUMENTS"
