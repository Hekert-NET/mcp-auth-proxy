#!/bin/bash
set -euo pipefail
umask 077
# Only internal Keycloak admin endpoint. No user/credential data is exported.
base=http://keycloak:8080/auth
password=$(cat /bootstrap/admin_password)
response=$(curl -fsS --max-time 15 -X POST "$base/realms/master/protocol/openid-connect/token" \
  --data-urlencode grant_type=password --data-urlencode client_id=admin-cli \
  --data-urlencode username=gateway-admin --data-urlencode "password=$password")
token=$(jq -er .access_token <<< "$response")
unset password response
admin() { curl -fsS --max-time 15 -H "Authorization: Bearer $token" -H 'Content-Type: application/json' "$@"; }
mapper='{"name":"gateway-subject","protocol":"openid-connect","protocolMapper":"oidc-sub-mapper","config":{"access.token.claim":"true","introspection.token.claim":"true"}}'
for client in gateway-account clockify-mcp; do
  id=$(admin "$base/admin/realms/mcp/clients?clientId=$client" | jq -er --arg client "$client" '[.[]|select(.clientId==$client)] | if length==1 then .[0].id else error("Expected one managed client") end')
  path="$base/admin/realms/mcp/clients/$id/protocol-mappers/models"
  current=$(admin "$path")
  existing=$(jq -r '.[]|select(.name=="gateway-subject")|.id' <<< "$current")
  if [[ -z "$existing" ]]; then
    admin -X POST --data "$mapper" "$path" >/dev/null
  else
    jq -c --arg id "$existing" '.+{id:$id}' <<< "$mapper" | admin -X PUT --data @- "$path/$existing" >/dev/null
  fi
  admin "$path" | jq -e 'any(.[]; .name=="gateway-subject" and .protocolMapper=="oidc-sub-mapper" and .config["access.token.claim"]=="true" and .config["introspection.token.claim"]=="true")' >/dev/null
done
echo "Keycloak subject mapping verified for both managed clients."

# Reconcile the intended username-only registration profile for existing realms.
# Keycloak imports realm files only once. Preserve all unrelated attributes/validators.
profile_url="$base/admin/realms/mcp/users/profile"
profile=$(admin "$profile_url")
without_required='
  .attributes |= map(
    if .name == "email" or .name == "firstName" or .name == "lastName"
    then del(.required)
    else .
    end
  )'
updated=$(jq -ce "$without_required" <<< "$profile")
if [[ "$(jq -Sc . <<< "$profile")" != "$(jq -Sc . <<< "$updated")" ]]; then
  admin -X PUT --data "$updated" "$profile_url" >/dev/null
fi
admin "$profile_url" | jq -e '(.attributes | any(.name == "username")) and
  ([.attributes[] | select(.name == "email" or .name == "firstName" or .name == "lastName") | has("required")] | all(. == false))' >/dev/null
echo "Keycloak username-only registration profile verified."
