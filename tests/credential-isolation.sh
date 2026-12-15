#!/usr/bin/env bash
# Disposable CI services with fake credentials only. Never run on production infrastructure.
set -euo pipefail
pg="mcp-ci-postgres-${GITHUB_RUN_ID:-$$}"
bao="mcp-ci-openbao-${GITHUB_RUN_ID:-$$}"
cleanup(){ docker rm -f "$pg" "$bao" >/dev/null 2>&1 || true; }
trap cleanup EXIT
docker run -d --name "$pg" -e POSTGRES_PASSWORD=ci-only -e POSTGRES_DB=gateway -p 127.0.0.1:15432:5432 postgres:16 >/dev/null
docker run -d --name "$bao" --cap-add=IPC_LOCK -p 127.0.0.1:18200:8200 ghcr.io/openbao/openbao:2.4.4@sha256:01bdba095690b1fe7cc1ec956ca422cfe01fd9a994ea28d9a6a2f84886dc9569 server -dev -dev-root-token-id=ci-root -dev-listen-address=0.0.0.0:8200 >/dev/null
for i in $(seq 1 60); do
  if docker exec "$pg" pg_isready -U postgres -d gateway >/dev/null 2>&1 && curl -fsS http://127.0.0.1:18200/v1/sys/health >/dev/null 2>&1; then break; fi
  sleep 1
done
docker exec -i "$pg" psql -v ON_ERROR_STOP=1 -U postgres -d gateway < migrations/001_credentials.sql
docker exec -i "$pg" psql -v ON_ERROR_STOP=1 -U postgres -d gateway <<'SQL'
CREATE ROLE gateway LOGIN PASSWORD 'ci-runtime-only';
GRANT USAGE ON SCHEMA public TO gateway;
GRANT SELECT, INSERT, UPDATE, DELETE ON credentials TO gateway;
SQL
api(){ curl -fsS -H 'X-Vault-Token: ci-root' -H 'Content-Type: application/json' --request POST "$@"; }
api --data '{"type":"transit"}' http://127.0.0.1:18200/v1/sys/mounts/transit >/dev/null
api --data '{"type":"aes256-gcm96","derived":true,"exportable":false,"allow_plaintext_backup":false}' http://127.0.0.1:18200/v1/transit/keys/mcp-credentials >/dev/null
jq -Rs '{policy:.}' config/openbao-policy.hcl | api --data @- http://127.0.0.1:18200/v1/sys/policies/acl/gateway >/dev/null
api --data '{"id":"ci-runtime-token","policies":["gateway"],"no_default_policy":true,"ttl":"15m"}' http://127.0.0.1:18200/v1/auth/token/create >/dev/null
export CI_TEST_DATABASE_URL='postgresql://gateway:ci-runtime-only@127.0.0.1:15432/gateway?sslmode=disable'
export CI_TEST_BAO_URL='http://127.0.0.1:18200' CI_TEST_BAO_TOKEN='ci-runtime-token'
cargo +stable test two_user_credential_isolation -- --ignored --nocapture

cargo +stable test authorized_clockify_gateway_to_mock -- --ignored --nocapture
