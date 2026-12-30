#!/bin/bash
set -euo pipefail
export MCP_TAG=smoke
export HNET_PUBLISH=127.0.0.1:18080
export HNET_PUBLIC_URL=https://localhost:18443
export COMPOSE_PROJECT_NAME=mcp-smoke-${GITHUB_RUN_ID:-$$}
current_phase=setup
phase() {
  current_phase="$1"
  printf '\n[stack-smoke] %s\n' "$current_phase"
}
container_diagnostics() {
  local service id
  for service in setup postgres openbao vault-manager keycloak identity-init mcp-auth-proxy ingress; do
    id="$(docker compose ps -a -q "$service" 2>/dev/null)" || continue
    if [[ -z "$id" ]]; then
      printf '%s: container not created\n' "$service"
      continue
    fi
    printf '%s: ' "$service"
    # Allowlist runtime fields only: no Env, health command/output, or vault logs.
    docker inspect --format 'status={{.State.Status}} exit={{.State.ExitCode}} oom={{.State.OOMKilled}} restarts={{.RestartCount}} started={{.State.StartedAt}} finished={{.State.FinishedAt}}{{with .State.Health}} health={{.Status}} failing_streak={{.FailingStreak}}{{range .Log}}{{printf "\n"}}health_probe start={{.Start}} end={{.End}} exit={{.ExitCode}}{{end}}{{end}}' "$id" || true
  done
}
cleanup() {
  local rc=$?
  if [[ "$rc" != 0 ]]; then
    printf '[stack-smoke] failed phase=%s exit=%s\n' "$current_phase" "$rc" >&2
    container_diagnostics >&2 || true
  fi
  docker compose down -v --remove-orphans >/dev/null 2>&1 || true
  return "$rc"
}
trap cleanup EXIT
phase select_test_image
# Reuse the image already built by the current CI job.
if docker image inspect gateway-check >/dev/null 2>&1; then docker tag gateway-check mcp-auth-proxy:smoke; else docker tag mcp-auth-proxy:ci mcp-auth-proxy:smoke; fi
phase validate_compose
docker compose config -q
phase validate_caddy
docker run --rm --cap-drop=ALL --security-opt no-new-privileges --entrypoint caddy "mcp-auth-proxy:$MCP_TAG" validate --config /app/stack/Caddyfile --adapter caddyfile
phase database_passwords_from_settings
setup_run() { docker run --rm --network none -u 0:0 -e PUBLIC_BASE_URL=https://localhost -e DATABASE_SERVER=db.test:5432 "$@"; }
if setup_run -e GATEWAY_DATABASE_PASSWORD=x --entrypoint /bin/bash "mcp-auth-proxy:$MCP_TAG" /app/stack/setup.sh; then
  echo "setup accepted an external database without password"; exit 1
fi
setup_run -e GATEWAY_DATABASE_PASSWORD='a@b:c/d%e' -e KEYCLOAK_DATABASE_PASSWORD='k$"x' --entrypoint /bin/bash "mcp-auth-proxy:$MCP_TAG" -ec '
  # An earlier generated password must be replaced.
  mkdir -p /bootstrap/pg; echo old > /bootstrap/pg/gateway_password
  /bin/bash /app/stack/setup.sh
  grep -Fqx "postgresql://gateway:a%40b%3Ac%2Fd%25e@db.test:5432/gateway?sslmode=disable" /bootstrap/gateway/database_url
  grep -Fqx "k\$\"x" /bootstrap/keycloak/db_password'
setup_run -e GATEWAY_DATABASE_PASSWORD=x -e KEYCLOAK_DATABASE_PASSWORD=x -e GATEWAY_DATABASE=gw_test -e GATEWAY_DATABASE_USER=gw_role --entrypoint /bin/bash "mcp-auth-proxy:$MCP_TAG" -ec '
  /bin/bash /app/stack/setup.sh
  grep -Fqx "postgresql://gw_role:x@db.test:5432/gw_test?sslmode=disable" /bootstrap/gateway/database_url'
if [[ "${PORTAL_BROWSER_TEST:-0}" == 1 ]]; then
  # The browser test reads the account mail from a fake mail API on this host.
  export COMPOSE_FILE=compose.yaml:compose.override.yaml:tests/compose.mail.yaml
  export MAIL_API_URL=http://mail-test:18090 MAIL_API_KEY=test-mail-key MAIL_FROM=noreply@mcp.example.test
fi
phase start_stack
docker compose up -d --no-build --wait --wait-timeout 300
curl -fsS http://127.0.0.1:18080/healthz
phase verify_public_redirect
headers="$(curl -sSI -H 'Host: mcp.example.test' http://127.0.0.1:18080/ | tr -d '\r')"
grep -Eq '^HTTP/[^ ]+ 302([[:space:]]|$)' <<< "$headers"
grep -Eiq '^location:[[:space:]]*/account$' <<< "$headers"
phase verify_keycloak_discovery_and_private_routes
curl -fsS http://127.0.0.1:18080/.well-known/openid-configuration/auth/realms/mcp | jq -e '.issuer=="https://localhost:18443/auth/realms/mcp"' >/dev/null
test "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18080/auth/realms/master/.well-known/openid-configuration)" = 404
phase verify_account_page
curl -fsS http://127.0.0.1:18080/account | grep -q 'MCP Gateway'
curl -fsS http://127.0.0.1:18080/auth/realms/mcp/.well-known/openid-configuration | jq -e '.issuer=="https://localhost:18443/auth/realms/mcp"' >/dev/null
phase verify_clockify_discovery
bash tests/clockify-discovery.sh "$HNET_PUBLIC_URL" http://127.0.0.1:18080
if [[ "${CLOCKIFY_AUTOMATIC_CONNECT_TEST:-0}" == 1 ]]; then
  phase verify_clockify_automatic_client_registration
  bash tests/clockify-automatic-connect.sh
  phase verify_existing_keycloak_realm_without_basic_scope
  bash tests/legacy-keycloak-realm.sh
  phase verify_existing_realm_registration_after_reconciliation
  bash tests/clockify-automatic-connect.sh
fi
test "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18080/auth/admin/)" = 404
if [[ "${PORTAL_BROWSER_TEST:-0}" == 1 ]]; then
  phase install_browser_fixture
  browser_tmp=$(mktemp -d)
  npm install --prefix "$browser_tmp" --no-audit --no-fund playwright@1.56.1
  "$browser_tmp/node_modules/.bin/playwright" install chromium
  phase verify_browser_origin
  PLAYWRIGHT_MODULE="$browser_tmp/node_modules/playwright" node tests/portal-origin.mjs
  openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj '/CN=localhost' -keyout "$browser_tmp/tls.key" -out "$browser_tmp/tls.crt" >/dev/null 2>&1
  phase verify_browser_registration_login_and_credentials
  PLAYWRIGHT_MODULE="$browser_tmp/node_modules/playwright" E2E_TLS_KEY="$browser_tmp/tls.key" E2E_TLS_CERT="$browser_tmp/tls.crt" node tests/portal-e2e.mjs
  rm -rf "$browser_tmp"
fi
phase verify_vault_restart
docker compose restart openbao
for i in $(seq 1 60); do
  if docker compose exec -T vault-manager curl -fsS http://openbao:8200/v1/sys/health >/dev/null 2>&1; then echo "Vault unsealed after restart"; exit 0; fi
  sleep 2
done
exit 1
