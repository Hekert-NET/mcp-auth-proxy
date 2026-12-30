#!/bin/bash
set -euo pipefail
umask 077
base="${PUBLIC_BASE_URL%/}"
[[ "$base" =~ ^https://[a-zA-Z0-9.-]+(:[0-9]+)?$ ]] || { echo "Invalid public HTTPS URL"; exit 1; }
server="${DATABASE_SERVER:-postgres:5432}"
database="${GATEWAY_DATABASE:-gateway}"
database_user="${GATEWAY_DATABASE_USER:-gateway}"
[[ "$server" =~ ^[a-zA-Z0-9.-]+:[0-9]+$ ]] || { echo "Invalid DATABASE_SERVER, expected host:port"; exit 1; }
[[ "$database" =~ ^[a-z][a-z0-9_]*$ ]] || { echo "Invalid GATEWAY_DATABASE"; exit 1; }
[[ "$database_user" =~ ^[a-z][a-z0-9_]*$ ]] || { echo "Invalid GATEWAY_DATABASE_USER"; exit 1; }
for d in pg gateway keycloak import theme bao bao-data recovery; do mkdir -p "/bootstrap/$d"; done
# Generate once; never replace a generated secret or encryption key on redeploy.
make_secret() {
  local f=$1
  if [[ ! -s "$f" ]]; then
    openssl rand -hex 32 > "$f.tmp"
    mv "$f.tmp" "$f"
  fi
}
make_secret /bootstrap/pg/admin_password
# Database passwords come from the settings when given, so changing one there is enough. Only the bundled
# PostgreSQL may use generated ones: an external server cannot know those.
database_password() {
  local f=$1 name=$2
  if [[ -n "${!name:-}" ]]; then
    printf '%s\n' "${!name}" > "$f.tmp"
    mv "$f.tmp" "$f"
  elif [[ "$server" != postgres:5432 ]]; then
    echo "Missing $name: required with an external DATABASE_SERVER"; exit 1
  else
    make_secret "$f"
  fi
}
database_password /bootstrap/pg/gateway_password GATEWAY_DATABASE_PASSWORD
database_password /bootstrap/pg/keycloak_password KEYCLOAK_DATABASE_PASSWORD
make_secret /bootstrap/keycloak/admin_password
make_secret /bootstrap/gateway/introspection_secret
make_secret /bootstrap/gateway/portal_secret
make_secret /bootstrap/keycloak/mcp_client_secret
install -m 0444 /bootstrap/pg/keycloak_password /bootstrap/keycloak/db_password
printf 'postgresql://%s:%s@%s/%s?sslmode=disable\n' "$database_user" "$(jq -rR @uri /bootstrap/pg/gateway_password)" "$server" "$database" > /bootstrap/gateway/database_url
install -m 0555 /app/stack/postgres-init.sh /bootstrap/pg/10-gateway.sh
install -m 0444 /app/migrations/001_credentials.sql /bootstrap/pg/schema.sql
# schema.sql must not run as an independent init script; move it outside the init directory's SQL glob.
mv /bootstrap/pg/schema.sql /bootstrap/pg/schema.data
chmod 0444 /bootstrap/pg/*password
chmod 0444 /bootstrap/keycloak/*password /bootstrap/keycloak/mcp_client_secret
chown -R 10001:10001 /bootstrap/gateway /bootstrap/recovery
chmod 0700 /bootstrap/gateway /bootstrap/recovery
chmod 0400 /bootstrap/gateway/{introspection_secret,portal_secret,database_url}
chown -R 100:1000 /bootstrap/bao-data
chmod 0700 /bootstrap/bao-data
install -m 0444 /app/stack/openbao.hcl /bootstrap/bao/server.hcl
cp -R /app/keycloak-theme/mcp-gateway /bootstrap/theme/
chmod -R a+rX /bootstrap/theme
if [[ -f /bootstrap/import/public-base && "$(cat /bootstrap/import/public-base)" != "$base" ]]; then
  echo "Public URL changed; existing Keycloak realm must be migrated explicitly."; exit 1
fi
# Keycloak imports only on initial realm creation. Never rotate existing client secrets silently.
jq -n --arg base "$base" \
  --rawfile resource /bootstrap/gateway/introspection_secret \
  --rawfile portal /bootstrap/gateway/portal_secret \
  --rawfile mcp /bootstrap/keycloak/mcp_client_secret \
  --arg google "${GOOGLE_CLIENT_ID:-}" --arg googleSecret "${GOOGLE_CLIENT_SECRET:-}" \
  -f /app/stack/realm.jq > /bootstrap/import/mcp-realm.json.tmp
mv /bootstrap/import/mcp-realm.json.tmp /bootstrap/import/mcp-realm.json
printf '%s\n' "$base" > /bootstrap/import/public-base
chown -R 1000:0 /bootstrap/import
chmod 0700 /bootstrap/import
chmod 0400 /bootstrap/import/*
echo "Stack configuration prepared (secrets not logged)."
