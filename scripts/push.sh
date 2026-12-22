#!/bin/bash
# push.sh [remote] [branch] — the only sanctioned push wrapper for this repo.
#
# Encodes three hard-won rules (each cost real time once):
#   1. LEASE FIRST: the estate pre-push hook refuses without a live repo
#      lease (repo-lease acquire <repo> <ttl>).
#   2. PIPEFAIL: `cmd | tail` masks failures; a broken file was committed
#      because of exactly that (2026-12-22).
#   3. VERIFY AFTER: a SIGTERM'd push fails silently; check
#      rev-list --count origin/<branch>..<branch> == 0 before claiming done.
set -euo pipefail
# Estate consolidation: the canonical wrapper lives in
# SimpleInfrastructureStack/ops/hosting/push-verified.sh. Use it when the
# checkout is present; this script is the self-contained fallback.
ESTATE_PUSH="$HOME/dev/src/github.com/WyattAu/SimpleInfrastructureStack/ops/hosting/push-verified.sh"
if [ -x "$ESTATE_PUSH" ]; then
  exec "$ESTATE_PUSH" "${1:-origin}" "${2:-$(git branch --show-current)}"
fi
repo=$(basename "$(git rev-parse --show-toplevel)")
remote=${1:-origin}
branch=${2:-$(git branch --show-current)}

repo-lease acquire "$repo" 240
git push "$remote" "$branch"
ahead=$(git rev-list --count "$remote/$branch".."$branch")
if [ "$ahead" -ne 0 ]; then
  echo "PUSH UNVERIFIED: $ahead commits still ahead" >&2
  exit 1
fi
echo "PUSH VERIFIED: $repo $branch is up to date with $remote"
