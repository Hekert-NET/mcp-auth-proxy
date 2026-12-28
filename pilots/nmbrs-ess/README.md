# Nmbrs ESS - read-only local pilot

This standalone Python MCP experiment is **not enabled in the gateway** and is not a replacement for the official Nmbrs API. It uses only an already-authorized employee portal via ordinary Chromium navigation. Do not deploy it publicly or use it against an employer's portal if automated access is not permitted. No passwords, cookies, tokens, browser profiles, salary documents or real employee identities belong in Git, MCP settings or logs.

## Release status

This pilot lives under `pilots/nmbrs-ess` deliberately: the Rust gateway requires a manifest for every directory under `integrations`, and the pilot must not be auto-discovered or included in the running gateway image. The separately supplied `integrations/nmbrs/manifest.toml` is intentionally disabled. Merging this source is not activation or a production rollout. No login link is available until the authenticated, isolated worker and live acceptance gate are completed.

## Local workflow (Linux, single operator)

1. Install in a dedicated Linux account with a graphical session: `python -m venv .venv && .venv/bin/pip install -r requirements.txt && .venv/bin/playwright install chromium`.
2. Run `.venv/bin/python nmbrs_ess.py login`. Manually sign into the official Nmbrs page, including MFA, if required. Decline any browser password-save prompt. Close via Enter when done. The browser profile remains on the host (mode 0700); disk encryption and user isolation are the operator's responsibility. Never export storage state or forward session cookies. Login mode does not store passwords itself.
3. An operator must inspect the **actual** signed-in ESS account and verify the portal origin, exact self-identity marker, fixed read-only page paths, ready markers, and selectors for *only* own data. Copy `config.example.json` to `~/.config/nmbrs-ess/config.json` and chmod 600. Remove every page not verified. Do not configure buttons, edit dashboards, admin views, or non-employee scopes. The example is intentionally invalid. No selector or target URL is accepted from a tool caller.
4. Run `.../nmbrs_ess.py serve` as local stdio MCP. The tool functions fail closed if configuration, identity, login or page shape is missing. No HTTP listener or remotely exposed browser exists. No silent retries or attempts to bypass access controls.

## Tools

Read own visible payslip list, annual statement list, leave balance and leave requests. Optionally read the text of one PDF when a live-verified `download` selector exists inside the exact listed row and matches a visible same-origin `a[download]` link. The download is temporary and deleted. Sites that use another mechanism are deliberately unsupported until verified. The portal may paginate or filter; results are explicitly not a complete history. No leave submission, cancellation, approval, profile change, or payroll modification exists in this pilot.

## Session life and gateway integration

The Chromium persistent profile and the gateway OAuth session are different. Keycloak token refresh does not refresh Nmbrs. Ordinary cookies may persist across browser restarts; expiry, logout and MFA are still dictated by Nmbrs. Close any other Chromium using this profile before reading or signing in again. There is no keepalive loop. Nmbrs documents automatic termination after 60 minutes of inactivity ([official guidance](https://support.payroll.nmbrs.com/hc/nl/articles/360000451172-Veiligheidstips)); do not defeat this with synthetic requests. Return a reconnect-required response when the session is no longer authorized. Use the normal employee login, with MFA when requested. If login is needed, sign in again manually. Chromium may reject headless access; do not circumvent this. This pilot runs directly over local MCP stdio only. To add it to Hekert.net, design a dedicated authenticated worker per user (no shared browser profile), bind the gateway identity to that worker, scope requests, protect the private profile volume at rest, and provide explicit reconnect/logout. Do not expose devtools or use a shared noVNC browser session. Review terms and employer authorization before enabling any remote use.

## Tests

`python -m unittest -v` executes synthetic tests without real Nmbrs traffic. The real-browser fixture is skipped if system Chromium is unavailable. Live verification is a separate acceptance gate: prove normal login, exact identity match, four read screens, optional PDF download, session restart, expiry behavior and no data from another employee. No live selectors have been established. No deployment until that gate passes.

## Private worker transport (stage 2, not activated)

`private_worker.py` provides a stateless JSON MCP transport with the same six
read-only tools. It binds **only** to `127.0.0.1`, requires an independent
random worker key on every request, rejects browser origins/cookies, and
never offers a network login, browser control or session export. Run each
worker under its own Linux account and dedicated profile/config/key directories.
Do not share these directories between gateway users. Use private encrypted
storage and never enter a payroll password in the gateway's credential field.

Example after verifying the normal portal login and private page configuration:

```sh
python private_worker.py init-key --key-file "$HOME/.config/nmbrs-ess/worker.key" \
  --profile "$HOME/.local/share/nmbrs-ess/profile" --config "$HOME/.config/nmbrs-ess/config.json"
python private_worker.py serve --key-file "$HOME/.config/nmbrs-ess/worker.key" \
  --profile "$HOME/.local/share/nmbrs-ess/profile" --config "$HOME/.config/nmbrs-ess/config.json"
```

The first command creates the key privately without printing it. A trusted
operator transfers the worker credential into the owner's encrypted gateway
credential store using an approved private channel, not the Nmbrs credential.
A private, authenticated TLS ingress (restricted source/network and correct
loopback upstream Host) is required before connecting the gateway. Never
publish the loopback worker, a remote browser debug port, or a shared VNC
session to the Internet. The disabled gateway manifest has an intentionally
invalid upstream, tool allowlist and no installed identity-provider client.
Activation requires an exact verified Keycloak subject UUID (`NMBRS_GATEWAY_SUBJECT`) and the verified private HTTPS `/mcp` endpoint (`NMBRS_WORKER_URL`), configured privately in the deployment. The owner restriction is also enforced in gateway invocation, credential access, account portal and connect wizard.
Enabling it alone is insufficient and must not be used as a shortcut.

Next acceptance gates: isolated authenticated interactive login/reconnect for
that gateway identity, verified own-employee selectors, independent worker
credential/identity binding, scoped Keycloak MCP client, authenticated private
transport and full end-to-end account-isolation test. Confirm employer/portal
permission for automated read access before production. No persistent document
copies or periodic synthetic calls to keep the payroll login alive.
