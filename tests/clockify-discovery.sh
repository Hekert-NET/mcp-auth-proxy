#!/usr/bin/env bash
# Read-only positive contract check; no account, token or upstream credential.
set -euo pipefail

public_origin=${1:-https://mcp.hekert.net}
transport_origin=${2:-"$public_origin"}
public_origin=${public_origin%/}
transport_origin=${transport_origin%/}
issuer="$public_origin/auth/realms/mcp"
metadata="/.well-known/oauth-protected-resource/clockify"

response=$(curl -sS --max-time 20 -D - -o /dev/null -w '\n%{http_code}' \
  -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' \
  --data '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"clockify-discovery-check","version":"1"}}}' \
  "$transport_origin/clockify")
test "$(printf '%s\n' "$response" | tail -n 1)" = 401
printf '%s\n' "$response" | grep -i '^www-authenticate:' | grep -F 'Bearer ' | grep -F "resource_metadata=\"$public_origin$metadata\"" >/dev/null

curl -fsS --max-time 20 "$transport_origin$metadata" | jq -e \
  --arg resource "$public_origin/clockify" --arg issuer "$issuer" \
  '.resource == $resource and (.authorization_servers | index($issuer) != null)
  and (.scopes_supported | index("clockify:invoke") != null)' >/dev/null

curl -fsS --max-time 20 "$transport_origin/.well-known/oauth-authorization-server/auth/realms/mcp" | jq -e \
  --arg issuer "$issuer" --arg registration "$public_origin/oauth/register" --arg public_origin "$public_origin" \
  '.issuer == $issuer and .registration_endpoint == $registration
  and .authorization_response_iss_parameter_supported == true
  and (.token_endpoint_auth_methods_supported | index("none") != null)
  and .authorization_endpoint == ($public_origin + "/oauth/authorize")
  and .token_endpoint == ($issuer + "/protocol/openid-connect/token")
  and (.code_challenge_methods_supported | index("S256") != null)
  and (.token_endpoint_auth_methods_supported | index("client_secret_basic") != null or index("client_secret_post") != null)' >/dev/null

echo 'Clockify protected resource and authorization metadata verified.'
