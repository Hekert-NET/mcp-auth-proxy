#!/bin/bash
# Locate an immutable artifact from an authorized upstream run.
# Usage: find-release-artifact.sh <candidate|tested> <fingerprint> <target-commit>
# Emits {"id","run","sha"} JSON. Waits while the matching upstream run is still
# queued/running; fails fast when it failed or built different source.
set -euo pipefail
kind=$1; fingerprint=$2; target=$3
[[ "$fingerprint" =~ ^[0-9a-f]{64}$ && "$target" =~ ^[0-9a-f]{40}$ ]]
[[ "$GITHUB_REPOSITORY" == Hekert-NET/mcp-auth-proxy ]]
case "$kind" in
  candidate) branch=develop; workflow=release-develop.yml; upstream="Develop release build" ;;
  tested) branch="test"; workflow=promote-test.yml; upstream="Test verification" ;;
  *) exit 2 ;;
esac
name="$kind-$fingerprint"
attempts=${FIND_ATTEMPTS:-120}
for attempt in $(seq 1 "$attempts"); do
  # Only this repository, named workflow, protected branch, push/manual runs by
  # the owner; never trust PR artifacts or another repository. Newest first.
  runs=$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/$workflow/runs?branch=$branch&per_page=50" \
    --jq '.workflow_runs[] | select((.event=="push" or .event=="workflow_dispatch") and .actor.login=="KevinHekert" and .head_repository.full_name=="Hekert-NET/mcp-auth-proxy") | [.id,.head_sha,.status,(.conclusion // "none")] | @tsv')
  pending=0
  while IFS=$'\t' read -r run sha status conclusion; do
    [[ "$run" =~ ^[0-9]+$ && "$sha" =~ ^[0-9a-f]{40}$ ]] || continue
    git cat-file -e "$sha^{commit}" 2>/dev/null || continue
    git merge-base --is-ancestor "$sha" "$target" || continue
    if [[ "$status" != completed ]]; then
      # A newer run for this lineage is still busy: its result decides.
      pending=1; break
    fi
    if [[ "$conclusion" == success ]]; then
      artifacts=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/artifacts?per_page=100")
      match=$(jq -c --arg name "$name" --argjson run "$run" --arg sha "$sha" '[.artifacts[] | select(.name==$name and .expired==false)] | if length==1 then {id:.[0].id,run:$run,sha:$sha} else empty end' <<< "$artifacts")
      if [[ -n "$match" ]]; then printf '%s\n' "$match"; exit 0; fi
      # Never fall back to an older candidate: that would promote other source.
      echo "Newest successful $upstream run $run ($sha) has no unexpired '$name' artifact: source differs or artifact expired." >&2
      echo "Re-run '$upstream' (workflow_dispatch on $branch) for exactly this source." >&2
      exit 1
    fi
    # Newest relevant run did not succeed (failure/cancelled): do not fall back
    # to an older, possibly different, candidate.
    if [[ "$conclusion" != skipped ]]; then
      echo "$upstream run $run for $sha ended with '$conclusion'. Fix and re-run it before promoting." >&2
      exit 1
    fi
  done <<< "$runs"
  if [[ "$pending" == 0 && "$attempt" -gt 8 ]]; then
    break
  fi
  echo "Waiting for $upstream of this source ($attempt/$attempts)" >&2
  sleep "${FIND_SLEEP:-15}"
done
echo "No eligible $kind artifact for this source. Run '$upstream' (workflow_dispatch on $branch) for exactly this source first; artifacts expire after 30 days." >&2
exit 1
