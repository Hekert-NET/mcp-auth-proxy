#!/bin/bash
set -euo pipefail
umask 077
url=http://openbao:8200/v1
req() { curl --max-time 10 -fsS "$@"; }
until req "$url/sys/init" >/dev/null 2>&1; do sleep 2; done
if [[ "$(req "$url/sys/init" | jq -r .initialized)" == false ]]; then
  [[ ! -e /recovery/init.json ]] || { echo "Vault storage missing; refusing reinitialization"; exit 1; }
  req -X PUT -H 'Content-Type: application/json' --data '{"secret_shares":1,"secret_threshold":1}' "$url/sys/init" > /recovery/init.json.tmp
  jq -e '.root_token and (.keys_base64[0] | length > 0)' /recovery/init.json.tmp >/dev/null
  mv /recovery/init.json.tmp /recovery/init.json
fi
[[ -s /recovery/init.json ]] || { echo "Vault recovery material missing"; exit 1; }
root=$(jq -er .root_token /recovery/init.json)
admin() { req -H "X-Vault-Token: $root" -H 'Content-Type: application/json' "$@"; }
unseal() {
  if [[ "$(req "$url/sys/seal-status" | jq -r .sealed)" == true ]]; then
    jq '{key:.keys_base64[0]}' /recovery/init.json | req -X PUT -H 'Content-Type: application/json' --data @- "$url/sys/unseal" | jq -e '.sealed == false' >/dev/null
  fi
}
unseal
if ! admin "$url/sys/mounts" | jq -e 'has("transit/")' >/dev/null; then
  admin -X POST --data '{"type":"transit"}' "$url/sys/mounts/transit" >/dev/null
fi
if ! admin "$url/transit/keys/mcp-credentials" >/dev/null 2>&1; then
  admin -X POST --data '{"type":"aes256-gcm96","derived":true,"exportable":false,"allow_plaintext_backup":false}' "$url/transit/keys/mcp-credentials" >/dev/null
fi
admin "$url/transit/keys/mcp-credentials" | jq -e '.data.derived == true and .data.exportable == false and .data.type == "aes256-gcm96"' >/dev/null
jq -Rs '{policy:.}' /app/openbao-policy.hcl | admin -X PUT --data @- "$url/sys/policies/acl/gateway" >/dev/null
while true; do
  unseal
  if [[ -s /runtime/bao_token ]] && jq -n --rawfile token /runtime/bao_token '{token:($token|rtrimstr("\n"))}' | admin -X POST --data @- "$url/auth/token/renew" >/dev/null 2>&1; then
    :
  else
    admin -X POST --data '{"policies":["gateway"],"no_default_policy":true,"period":"24h","renewable":true}' "$url/auth/token/create-orphan" | jq -er .auth.client_token > /runtime/bao_token.tmp
    chmod 0400 /runtime/bao_token.tmp
    mv /runtime/bao_token.tmp /runtime/bao_token
  fi
  sleep 30
done
