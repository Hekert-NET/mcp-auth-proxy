# Nmbrs ESS - read-only local pilot

This standalone Python MCP experiment is **not enabled in the gateway** and is not a replacement for the official Nmbrs API. It uses only an already-authorized employee portal via ordinary Chromium navigation. Do not deploy it publicly or use it against an employer's portal if automated access is not permitted. No passwords, cookies, tokens, browser profiles, salary documents or real employee identities belong in Git, MCP settings or logs.

## Release status

This pilot lives under `pilots/nmbrs-ess` deliberately: the Rust gateway requires a manifest for every directory under `integrations`, and the pilot must not be auto-discovered or included in the running gateway image. Merging this source is not activation or a production rollout. No login link is available until the authenticated, isolated worker and live acceptance gate are completed.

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
