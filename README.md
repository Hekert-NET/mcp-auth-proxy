# MCP Gateway

Self-hosted multi-user MCP integration gateway (Rust + React). This is a test release, not a production security certification.

## Start

compose.yaml includes gateway, frontend, Keycloak, OpenBao, bootstrap and internal ingress. compose.override.yaml, which docker compose reads by itself, adds PostgreSQL for local use and tests; a server uses an external PostgreSQL (see docs/deploy.md). Only ingress is published. HNetManager supplies the domain and port. Local manual use: set PUBLIC_BASE_URL to an HTTPS origin and run docker compose up -d --build. Do not expose the HTTP ingress directly; terminate TLS at your trusted reverse proxy. See docs/deploy.md for HNetManager. The database, vault, identity configuration and secrets live in persistent named volumes. Do not use docker compose down -v on an existing instance. Back up these volumes together.

Visit /account, register a local username and save the generated password (recovery by email only when account mail is configured, see docs/login.md). The Keycloak theme is a preview and must be browser tested. Google login is optional; set GOOGLE_CLIENT_ID/GOOGLE_CLIENT_SECRET before initial realm import. Existing realms are not overwritten on redeploy. For later changes use authenticated administrative access. Public admin endpoints are blocked by the bundled ingress. Open registration is intended only for controlled testing; restrict the site at the outer proxy or disable registration before wider release until abuse controls are reviewed.

Configure Clockify using your own API key. The portal never returns saved keys. MCP URL is /clockify, OAuth scope clockify:invoke, pre-registered confidential client clockify-mcp. Retrieve its generated secret only through the authenticated server console (see deploy docs); register the exact redirect URI shown by ChatGPT if different from the default stable callback. Actual ChatGPT/Clockify interoperability still needs testing.

## Security model

Credentials are encrypted using OpenBao Transit derived AES-256-GCM and bound to issuer, subject and integration. PostgreSQL stores ciphertext only. The gateway must decrypt at execution time: privileged infrastructure operators can access plaintext. Bundled mode uses internal HTTP only on isolated Docker networks for identity and vault; external browser/upstream traffic requires HTTPS. Auto-unseal keeps recovery material and the initial root token in a dedicated local volume mounted only by vault-manager, not the gateway. This is intentionally a single-host convenience setup, NOT independent key custody; for production replace auto-unseal with external key management and conduct security review. No hardcoded secrets or dev-mode vault in deployment. The runtime token is limited to transit encrypt/decrypt.

Separate OAuth audiences/scopes protect account vs invocation. Legacy MCP session translation binds session handles to identity/integration/credential revision. No stream resumption or multi-replica support. Optional integration-wide tool allowlist is not a full authorization system. Existing requests may complete after credential replacement. No admin-blind encryption, public security audit, or full browser and live provider tests yet.

CI runs unit tests, Docker build, real disposable two-user credential isolation and stack smoke tests. Protect repository branches and deployment environment; no self-hosted public PR runners. See docs/threat-model.md for detailed trust boundaries and docs/deploy.md for operations.
