#!/usr/bin/env bash
# Only runs inside the ephemeral CI stack; never run it on a persistent stack.
set -euo pipefail
case "${COMPOSE_PROJECT_NAME:-}" in
  mcp-smoke-*) ;;
  *) echo 'Refusing legacy-realm fixture outside the disposable smoke project.' >&2; exit 1 ;;
esac
docker compose run --rm --no-deps --entrypoint /bin/bash identity-init -s <<'FIXTURE'
set -euo pipefail
base=http://keycloak:8080/auth
password=$(cat /bootstrap/admin_password)
response=$(curl -fsS --max-time 15 -X POST "$base/realms/master/protocol/openid-connect/token" \
  --data-urlencode grant_type=password --data-urlencode client_id=admin-cli \
  --data-urlencode username=gateway-admin --data-urlencode "password=$password")
token=$(jq -er .access_token <<< "$response")
unset password response
admin() { curl -fsS --max-time 15 -H "Authorization: Bearer $token" -H 'Content-Type: application/json' "$@"; }
realm="$base/admin/realms/mcp"
# Rename the fixture's basic scope so no scope with that name exists, while
# preserving old client links and mappers as on an already-imported realm.
scope_id="$(admin "$realm/client-scopes" | jq -er '.[] | select(.name=="basic") | .id')"
scope_url="$realm/client-scopes/$scope_id"
admin "$scope_url" | jq -c '.name="fixture-legacy-basic"' |
  admin -X PUT --data @- "$scope_url" >/dev/null
admin "$realm/client-scopes" | jq -e 'all(.[]; .name!="basic")' >/dev/null
echo 'Disposable legacy realm prepared without a scope named basic.'
# An account from when users still chose a username.
admin -X PUT --data '{"registrationEmailAsUsername":false}' "$realm" >/dev/null
admin -X POST --data '{"username":"ci-legacy","email":"ci-legacy@example.test","emailVerified":true,"enabled":true}' "$realm/users" >/dev/null
FIXTURE
log=$(docker compose run --rm --no-deps identity-init)
echo "$log"
if [[ -n "${MAIL_API_KEY:-}" ]] && ! grep -q 'equal to the address: 1 changed, 0 not possible' <<< "$log"; then
  echo 'Existing account did not get its address as sign-in name.' >&2; exit 1
fi
