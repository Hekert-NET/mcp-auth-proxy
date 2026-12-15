#!/bin/bash
set -euo pipefail
base="${PUBLIC_BASE_URL%/}"
export OAUTH_ISSUER="$base/auth/realms/mcp"
export OAUTH_INTROSPECTION_URL=http://keycloak:8080/auth/realms/mcp/protocol/openid-connect/token/introspect
export PORTAL_AUTHORIZATION_URL="$OAUTH_ISSUER/protocol/openid-connect/auth"
export PORTAL_TOKEN_URL=http://keycloak:8080/auth/realms/mcp/protocol/openid-connect/token
exec /usr/local/bin/mcp-auth-proxy
