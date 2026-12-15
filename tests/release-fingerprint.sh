#!/bin/bash
set -euo pipefail
script="$(cd "$(dirname "$0")/.." && pwd)/scripts/release-fingerprint.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
git init -q
git config user.name "CI test"
git config user.email "ci@example.invalid"
printf 'initial\n' > source
printf 'first\n' > .hnet-deploy-request
git add .
git commit -qm initial
first=$(bash "$script")
printf 'second\n' > .hnet-deploy-request
git commit -qam marker
test "$(bash "$script")" = "$first"
printf 'changed\n' > source
git commit -qam source
test "$(bash "$script")" != "$first"
echo "Fingerprint regression passed"
