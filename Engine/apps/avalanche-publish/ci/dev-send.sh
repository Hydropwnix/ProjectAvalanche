#!/usr/bin/env bash
# dev-send.sh: the dev pointers to the first address' own server, which takes nothing else over this way and refuses a
# lower counter itself (`avalanche-publish receive` is the only command the key may start there).
#
# FIRST_ADDRESS: user@host. FIRST_ADDRESS_HOST_KEY: the server's line for known_hosts. FIRST_ADDRESS_KEY: the private SSH
# key; it is given to an agent and never written to a file.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
need RECORD FIRST_ADDRESS FIRST_ADDRESS_HOST_KEY FIRST_ADDRESS_KEY
hosts=$(mktemp)
echo "$FIRST_ADDRESS_HOST_KEY" > "$hosts"
agent=$(mktemp -d)
eval "$(ssh-agent -s -a "$agent/socket")" > /dev/null
trap 'ssh-agent -k > /dev/null; rm -r "$hosts" "$agent"' EXIT
# (a pipe: a here-string can be a file for a moment)
printf '%s\n' "$FIRST_ADDRESS_KEY" | ssh-add -q -
unset FIRST_ADDRESS_KEY
for system in linux-x64 windows-x64; do
  ssh -T -o BatchMode=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile="$hosts" -o ConnectTimeout=30 \
    "$FIRST_ADDRESS" receive < "$RECORD/v1/dev/$system.signed"
done
