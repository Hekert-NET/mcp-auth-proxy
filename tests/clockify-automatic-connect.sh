#!/usr/bin/env bash
# Disposable Compose test for connecting from an initially unconfigured MCP client.
set -euo pipefail

public_origin=https://localhost:18443
transport_origin=http://127.0.0.1:18080
redirect_uri=https://chatgpt.com/connector_platform_oauth_redirect
issuer="$public_origin/auth/realms/mcp"

printf '[clockify-connect] discover automatic client registration\n'
resource="$(curl -fsS --max-time 20 "$transport_origin/.well-known/oauth-protected-resource/clockify")"
jq -e --arg issuer "$issuer" --arg resource "$public_origin/clockify" \
  '.resource == $resource and .authorization_servers == [$issuer] and .scopes_supported == ["clockify:invoke"]' <<< "$resource" >/dev/null
metadata="$(curl -fsS --max-time 20 "$transport_origin/.well-known/oauth-authorization-server/auth/realms/mcp")"
registration="$(jq -er --arg origin "$public_origin" \
  '.registration_endpoint | select(type == "string" and startswith($origin + "/"))' <<< "$metadata")"
jq -e '.code_challenge_methods_supported | index("S256") != null' <<< "$metadata" >/dev/null

printf '[clockify-connect] register without a preconfigured client ID or secret\n'
request="$(jq -nc --arg redirect "$redirect_uri" '{
  client_name: "ChatGPT test client",
  redirect_uris: [$redirect],
  grant_types: ["authorization_code", "refresh_token"],
  response_types: ["code"],
  token_endpoint_auth_method: "none"
}')"
registration_response="$(curl -fsS --max-time 20 -H 'Content-Type: application/json' \
  --data "$request" "$transport_origin${registration#"$public_origin"}")"
jq -e --arg redirect "$redirect_uri" '
  (.client_id | type == "string" and length > 0) and
  (.redirect_uris == [$redirect]) and
  (.token_endpoint_auth_method == "none") and
  (has("client_secret") | not)
' <<< "$registration_response" >/dev/null
chatgpt_scope="$(jq -c '. + {scope: "openid offline_access clockify:invoke"}' <<< "$request")"
curl -fsS --max-time 20 -H 'Content-Type: application/json' --data "$chatgpt_scope" "$transport_origin/oauth/register" |
  jq -e '.scope == "clockify:invoke"' >/dev/null
printf '[clockify-connect] automatic client registration contract passed\n'

printf '[clockify-connect] verify scope, callback and management boundary\n'
for rejected in '{"redirect_uris":["https://example.com/callback"],"token_endpoint_auth_method":"none"}' '{"redirect_uris":["https://chatgpt.com/connector_platform_oauth_redirect"],"token_endpoint_auth_method":"none","scope":"clockify:credentials"}'; do
  status="$(curl -sS --max-time 20 -o /dev/null -w '%{http_code}' -H 'Content-Type: application/json' --data "$rejected" "$transport_origin/oauth/register")"
  test "$status" = 400
done
status="$(curl -sS --max-time 20 -o /dev/null -w '%{http_code}' -H 'Content-Type: application/json' --data '{}' "$transport_origin/auth/realms/mcp/clients-registrations/openid-connect")"
test "$status" = 404
