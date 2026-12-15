#!/bin/bash
# Locate an immutable artifact from an authorized, successful upstream run.
# Usage: find-release-artifact.sh <candidate|tested> <fingerprint> <target-commit>
# Emits artifact ID and run ID as JSON; waits only for matching promotion.
set -euo pipefail
kind=$1; fingerprint=$2; target=$3
[[ "$fingerprint" =~ ^[0-9a-f]{64}$ && "$target" =~ ^[0-9a-f]{40}$ ]]
[[ "$GITHUB_REPOSITORY" == Hekert-NET/mcp-auth-proxy ]]
case "$kind" in
  candidate) branch=develop; workflow=ci.yml ;;
  tested) branch=test; workflow=promote-test.yml ;;
  *) exit 2 ;;
esac
name="$kind-$fingerprint"
for attempt in $(seq 1 60); do
  # Only this repository, named workflow, protected branch, successful push/manual
  # run by the owner; never trust PR artifacts or another repository.
  runs=$(gh api --paginate "repos/$GITHUB_REPOSITORY/actions/workflows/$workflow/runs?branch=$branch&status=success&per_page=100" --jq '.workflow_runs[] | select((.event=="push" or .event=="workflow_dispatch") and .actor.login=="KevinHekert" and .head_repository.full_name=="Hekert-NET/mcp-auth-proxy") | [.id,.head_sha] | @tsv')
  while IFS=$'\t' read -r run sha; do
    [[ "$run" =~ ^[0-9]+$ && "$sha" =~ ^[0-9a-f]{40}$ ]] || continue
    git cat-file -e "$sha^{commit}" 2>/dev/null || continue
    git merge-base --is-ancestor "$sha" "$target" || continue
    artifacts=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/artifacts?per_page=100")
    match=$(jq -c --arg name "$name" --argjson run "$run" --arg sha "$sha" '[.artifacts[] | select(.name==$name and .expired==false)] | if length==1 then {id:.[0].id,run:$run,sha:$sha} else empty end' <<< "$artifacts")
    if [[ -n "$match" ]]; then printf '%s\n' "$match"; exit 0; fi
  done <<< "$runs"
  echo "Waiting for successful $kind artifact ($attempt/60)" >&2
  sleep 15
done
echo "No eligible $kind artifact: promote and test this exact source first (or rebuild explicitly if expired)." >&2
exit 1
