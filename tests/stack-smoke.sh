#!/bin/bash
set -euo pipefail
export MCP_TAG=smoke
export HNET_PUBLISH=127.0.0.1:18080
export HNET_PUBLIC_URL=https://gateway.example.invalid
export COMPOSE_PROJECT_NAME=mcp-smoke-${GITHUB_RUN_ID:-$$}
cleanup(){ docker compose down -v --remove-orphans >/dev/null 2>&1 || true; }
trap cleanup EXIT
# Reuse the image already built by the current CI job.
if docker image inspect gateway-check >/dev/null 2>&1; then docker tag gateway-check mcp-auth-proxy:smoke; else docker tag mcp-auth-proxy:ci mcp-auth-proxy:smoke; fi
docker compose config -q
docker compose up -d --no-build --wait --wait-timeout 300
curl -fsS http://127.0.0.1:18080/healthz
curl -fsS http://127.0.0.1:18080/account | grep -q 'MCP Gateway'
curl -fsS http://127.0.0.1:18080/auth/realms/mcp/.well-known/openid-configuration | jq -e '.issuer=="https://gateway.example.invalid/auth/realms/mcp"' >/dev/null
test "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18080/clockify)" = 401
test "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18080/auth/admin/)" = 404
if [[ "${PORTAL_BROWSER_TEST:-0}" == 1 ]]; then
  browser_tmp=$(mktemp -d)
  npm install --prefix "$browser_tmp" --no-audit --no-fund playwright@1.56.1
  "$browser_tmp/node_modules/.bin/playwright" install chromium
  PLAYWRIGHT_MODULE="$browser_tmp/node_modules/playwright" node tests/portal-origin.mjs
  rm -rf "$browser_tmp"
fi
docker compose restart openbao
for i in $(seq 1 60); do
  if docker compose exec -T vault-manager curl -fsS http://openbao:8200/v1/sys/health >/dev/null 2>&1; then echo "Vault unsealed after restart"; exit 0; fi
  sleep 2
done
exit 1
