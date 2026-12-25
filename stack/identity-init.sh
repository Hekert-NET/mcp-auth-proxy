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

# Current account details for the profile page. Only in introspection: tokens stay free of personal data.
id=$(admin "$base/admin/realms/mcp/clients?clientId=gateway-account" | jq -er '.[0].id')
path="$base/admin/realms/mcp/clients/$id/protocol-mappers/models"
current=$(admin "$path")
while read -r claim type attribute json; do
  details=$(jq -nc --arg claim "$claim" --arg type "$type" --arg attribute "$attribute" --arg json "$json" --argjson current "$current" '
    ("account-"+$claim) as $name | ($current|map(select(.name==$name).id)|first) as $id |
    {name:$name,protocol:"openid-connect",protocolMapper:$type,config:{"user.attribute":$attribute,"claim.name":("gateway_account."+$claim),
     "jsonType.label":$json,"access.token.claim":"false","id.token.claim":"false","userinfo.token.claim":"false","introspection.token.claim":"true"}} +
    (if $id then {id:$id} else {} end)')
  existing=$(jq -r '.id // empty' <<< "$details")
  if [[ -z "$existing" ]]; then admin -X POST --data "$details" "$path" >/dev/null
  else admin -X PUT --data "$details" "$path/$existing" >/dev/null; fi
done <<'CLAIMS'
username oidc-usermodel-attribute-mapper username String
first_name oidc-usermodel-attribute-mapper firstName String
last_name oidc-usermodel-attribute-mapper lastName String
email oidc-usermodel-attribute-mapper email String
email_verified oidc-usermodel-property-mapper emailVerified boolean
pending_email oidc-usermodel-attribute-mapper kc.email.pending String
CLAIMS
admin "$path" | jq -e '[.[]|select(.name|startswith("account-"))] | length==6 and
  all(.[]; .config["access.token.claim"]=="false" and .config["introspection.token.claim"]=="true")' >/dev/null
echo "Keycloak account details verified for the profile page."

# Mail for confirming accounts and passwords. Keycloak imports realm files only once, so set it here.
# With mail on, the confirmed address is also the sign-in name. Keycloak then keeps the two equal.
mail="${MAIL_ENABLED:-false}"
if [[ "$mail" == true && ! "${MAIL_FROM:-}" =~ ^[^@[:space:]]+@[^@[:space:]]+$ ]]; then
  echo "Missing or invalid MAIL_FROM: required with MAIL_API_KEY"; exit 1
fi
# Accounts from before this setting: sign-in name = address. The account itself, and so its saved keys, stays the same.
# An account without an address keeps its name until its owner enters one at the next sign-in.
# Before the setting goes on: after that Keycloak reports the address as the name while the stored one is still the old.
if [[ "$mail" == true ]] && admin "$base/admin/realms/mcp" | jq -e '.registrationEmailAsUsername!=true' >/dev/null; then
  # Keycloak only accepts another name while editing is on; the realm settings below turn it off again.
  admin -X PUT --data '{"editUsernameAllowed":true}' "$base/admin/realms/mcp" >/dev/null
  first=0; renamed=0; skipped=0
  while users=$(admin "$base/admin/realms/mcp/users?briefRepresentation=false&first=$first&max=100") && [[ "$(jq length <<< "$users")" != 0 ]]; do
    while read -r user; do
      if admin -X PUT --data "$user" "$base/admin/realms/mcp/users/$(jq -r .id <<< "$user")" >/dev/null 2>&1; then renamed=$((renamed+1))
      else skipped=$((skipped+1)); fi
    done < <(jq -c '.[] | select((.email // "")!="" and (.username|ascii_downcase)!=(.email|ascii_downcase)) | .username=.email' <<< "$users")
    first=$((first+100))
  done
  echo "Keycloak sign-in names equal to the address: $renamed changed, $skipped not possible."
fi
mail_realm=$(admin "$base/admin/realms/mcp" | jq -c --argjson on "$mail" --arg from "${MAIL_FROM:-}" '
  {realm, emailTheme:"mcp-gateway", verifyEmail:$on, resetPasswordAllowed:$on,
   registrationEmailAsUsername:$on, loginWithEmailAllowed:$on, editUsernameAllowed:false, duplicateEmailsAllowed:false,
   smtpServer:(if $on then {host:"mailer",port:"2525",from:$from,fromDisplayName:"MCP Gateway",auth:"false",ssl:"false",starttls:"false"} else {} end),
   # Default is five minutes, often too short for mail.
   attributes:((.attributes // {}) + {"actionTokenGeneratedByUserLifespan.verify-email":"86400","actionTokenGeneratedByUserLifespan.reset-credentials":"3600"}),
   eventsListeners:(((.eventsListeners // []) - ["email"]) + (if $on then ["email"] else [] end))}')
admin -X PUT --data "$mail_realm" "$base/admin/realms/mcp" >/dev/null
admin "$base/admin/realms/mcp" | jq -e --argjson on "$mail" '
  .emailTheme=="mcp-gateway" and .verifyEmail==$on and .resetPasswordAllowed==$on and .registrationEmailAsUsername==$on and .editUsernameAllowed==false and
  ((.eventsListeners|index("email"))!=null)==$on and ((.smtpServer.host=="mailer")==$on)' >/dev/null
# A new address only replaces the old one after confirmation, so changing it needs mail.
action_url="$base/admin/realms/mcp/authentication/required-actions/UPDATE_EMAIL"
admin "$action_url" | jq -c --argjson on "$mail" '.enabled=$on | .defaultAction=false' | admin -X PUT --data @- "$action_url" >/dev/null
admin "$action_url" | jq -e --argjson on "$mail" '.enabled==$on' >/dev/null
echo "Keycloak account mail verified (enabled: $mail)."

# Reconcile the intended registration profile for existing realms: an address when mail is on,
# otherwise a username only. Preserve all unrelated attributes/validators.
profile_url="$base/admin/realms/mcp/users/profile"
profile=$(admin "$profile_url")
requirements='
  .attributes |= map(
    if .name == "email" and $mail then .required = {"roles":["user"]}
    elif .name == "email" or .name == "firstName" or .name == "lastName"
    then del(.required)
    else .
    end
  )'
updated=$(jq -ce --argjson mail "$mail" "$requirements" <<< "$profile")
if [[ "$(jq -Sc . <<< "$profile")" != "$(jq -Sc . <<< "$updated")" ]]; then
  admin -X PUT --data "$updated" "$profile_url" >/dev/null
fi
admin "$profile_url" | jq -e --argjson mail "$mail" '(.attributes | any(.name == "username")) and
  ([.attributes[] | select(.name == "firstName" or .name == "lastName") | has("required")] | all(. == false)) and
  ([.attributes[] | select(.name == "email") | has("required")] == [$mail])' >/dev/null
echo "Keycloak registration profile verified."

# Add only a named public OAuth profile. The public registration endpoint
# returns metadata for this profile but cannot create or edit Keycloak clients.
# No change to the confidential portal account or existing Clockify client.
realm="$base/admin/realms/mcp"
public_base="$(printenv PUBLIC_BASE_URL)"
public_base="${public_base%/}"
public_client=clockify-chatgpt
callback=https://chatgpt.com/connector_platform_oauth_redirect
resource="$public_base/clockify"
existing="$(admin "$realm/clients?clientId=$public_client" | jq -ce --arg client "$public_client" '[.[]|select(.clientId==$client)]')"
if [[ "$existing" == "[]" ]]; then
  jq -nc --arg id "$public_client" --arg redirect "$callback" --arg resource "$resource" '
    def audience($value):
      {name:("audience-"+$value),protocol:"openid-connect",protocolMapper:"oidc-audience-mapper",
       config:{"included.custom.audience":$value,"access.token.claim":"true","id.token.claim":"false","introspection.token.claim":"true"}};
    {clientId:$id,name:"ChatGPT — Clockify",enabled:true,protocol:"openid-connect",publicClient:true,
     standardFlowEnabled:true,implicitFlowEnabled:false,directAccessGrantsEnabled:false,serviceAccountsEnabled:false,
     fullScopeAllowed:false,consentRequired:true,redirectUris:[$redirect],webOrigins:[],
     defaultClientScopes:["basic","clockify:invoke"],optionalClientScopes:["offline_access"],
     attributes:{"pkce.code.challenge.method":"S256","hnet-managed-profile":"clockify-chatgpt"},
     protocolMappers:[audience($resource),audience("gateway-resource"),
       {name:"gateway-subject",protocol:"openid-connect",protocolMapper:"oidc-sub-mapper",
        config:{"access.token.claim":"true","introspection.token.claim":"true"}}]}' |
    admin -X POST --data @- "$realm/clients" >/dev/null
fi
profile="$(admin "$realm/clients?clientId=$public_client" | jq -ce --arg client "$public_client" '[.[]|select(.clientId==$client)] | if length==1 then .[0] else error("Expected one managed public client") end')"
jq -e --arg redirect "$callback" '
  .attributes["hnet-managed-profile"] == "clockify-chatgpt" and
  .attributes["pkce.code.challenge.method"] == "S256" and
  .enabled and .publicClient and .consentRequired and .standardFlowEnabled and
  (.implicitFlowEnabled|not) and (.directAccessGrantsEnabled|not) and
  (.serviceAccountsEnabled|not) and (.fullScopeAllowed|not) and .redirectUris == [$redirect]
' <<< "$profile" >/dev/null
public_id=$(jq -er .id <<< "$profile")
available_scopes="$(admin "$realm/client-scopes")"
# Keycloak skips the consent page when no requested scope is marked visible,
# even if the client has consentRequired. Mark only Clockify invocation.
invoke_scope_id="$(jq -er '[.[]|select(.name=="clockify:invoke")] | if length==1 then .[0].id else error("Expected one Clockify invocation scope") end' <<< "$available_scopes")"
invoke_scope_url="$realm/client-scopes/$invoke_scope_id"
invoke_scope="$(admin "$invoke_scope_url")"
if ! jq -e '.attributes["display.on.consent.screen"] == "true"' <<< "$invoke_scope" >/dev/null; then
  jq -c '.attributes["display.on.consent.screen"]="true" | .attributes["consent.screen.text"]="Connect to Clockify using your saved account credential"' <<< "$invoke_scope" |
    admin -X PUT --data @- "$invoke_scope_url" >/dev/null
fi
admin "$invoke_scope_url" | jq -e '.name=="clockify:invoke" and .attributes["display.on.consent.screen"]=="true"' >/dev/null
# Older imported realms may predate Keycloak's built-in basic scope. Our
# own subject mapper is present for the public client, so basic is optional.
admin -X PUT "$realm/clients/$public_id/default-client-scopes/$invoke_scope_id" >/dev/null
basic_scope_id="$(jq -r '[.[]|select(.name=="basic")] | if length==1 then .[0].id elif length==0 then empty else error("Ambiguous Keycloak basic scope") end' <<< "$available_scopes")"
if [[ -n "$basic_scope_id" ]]; then
  admin -X PUT "$realm/clients/$public_id/default-client-scopes/$basic_scope_id" >/dev/null
else
  echo "Keycloak realm has no basic scope; using the managed Clockify subject mapper."
fi
public_mapper_path="$realm/clients/$public_id/protocol-mappers/models"
subject_mapper_id="$(admin "$public_mapper_path" | jq -er '[.[]|select(.name=="gateway-subject" and .protocolMapper=="oidc-sub-mapper")] | if length==1 then .[0].id else error("Expected one managed Clockify subject mapper") end')"
jq -c --arg id "$subject_mapper_id" '.+{id:$id} | .config["id.token.claim"]="true"' <<< "$mapper" |
  admin -X PUT --data @- "$public_mapper_path/$subject_mapper_id" >/dev/null
# Keycloak may attach realm defaults to newly created clients. Remove them
# only from this exact managed profile before the ingress can start.
defaults="$(admin "$realm/clients/$public_id/default-client-scopes")"
while IFS= read -r scope_id; do
  admin -X DELETE "$realm/clients/$public_id/default-client-scopes/$scope_id" >/dev/null
done < <(jq -r '.[]|select(.name!="basic" and .name!="clockify:invoke")|.id' <<< "$defaults")
# ChatGPT always requests "openid offline_access <scope>" so it can refresh the
# 5-minute access token. Keycloak rejects the whole authorization request when
# a requested scope is not assigned to the client, so offline_access must be the
# one optional scope. Consent is still required; refresh tokens keep the same
# Clockify audience and scope, and the gateway still introspects every request.
offline_scope_id="$(jq -er '[.[]|select(.name=="offline_access")] | if length==1 then .[0].id else error("Expected one Keycloak offline_access scope") end' <<< "$available_scopes")"
optional="$(admin "$realm/clients/$public_id/optional-client-scopes")"
while IFS= read -r scope_id; do
  admin -X DELETE "$realm/clients/$public_id/optional-client-scopes/$scope_id" >/dev/null
done < <(jq -r '.[]|select(.name!="offline_access")|.id' <<< "$optional")
admin -X PUT "$realm/clients/$public_id/optional-client-scopes/$offline_scope_id" >/dev/null
admin "$realm/clients/$public_id/default-client-scopes" |
  jq -e --arg basic "$basic_scope_id" 'map(.name) | sort == (if $basic=="" then ["clockify:invoke"] else ["basic","clockify:invoke"] end)' >/dev/null
admin "$realm/clients/$public_id/optional-client-scopes" | jq -e 'map(.name) == ["offline_access"]' >/dev/null
admin "$realm/clients/$public_id/protocol-mappers/models" | jq -e --arg resource "$resource" '
  (map(select(.protocolMapper=="oidc-audience-mapper")|.config["included.custom.audience"]) | sort)
    == ([$resource,"gateway-resource"] | sort)
  and any(.[]; .name=="gateway-subject" and .config["access.token.claim"]=="true" and .config["introspection.token.claim"]=="true" and .config["id.token.claim"]=="true")
' >/dev/null
echo "Verified ChatGPT public client: Clockify scope, offline_access refresh, exact callback, consent, and S256."
