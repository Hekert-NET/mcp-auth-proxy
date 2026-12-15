#!/bin/bash
set -euo pipefail
# PostgreSQL's own entrypoint runs this once on a new named volume.
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname postgres \
  --set=gateway_pw="$(cat /bootstrap/gateway_password)" --set=keycloak_pw="$(cat /bootstrap/keycloak_password)" <<'SQL'
CREATE ROLE gateway LOGIN PASSWORD :'gateway_pw';
CREATE ROLE keycloak LOGIN PASSWORD :'keycloak_pw';
CREATE DATABASE gateway;
CREATE DATABASE keycloak OWNER keycloak;
REVOKE CONNECT ON DATABASE gateway FROM PUBLIC;
REVOKE CONNECT ON DATABASE keycloak FROM PUBLIC;
GRANT CONNECT ON DATABASE gateway TO gateway;
GRANT CONNECT ON DATABASE keycloak TO keycloak;
SQL
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname gateway < /bootstrap/schema.data
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname gateway <<'SQL'
GRANT USAGE ON SCHEMA public TO gateway;
GRANT SELECT, INSERT, UPDATE, DELETE ON credentials TO gateway;
SQL
