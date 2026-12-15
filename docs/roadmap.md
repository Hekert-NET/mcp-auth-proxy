# Roadmap
- 0.1: Rust gateway, route manifests, personal user identity, Transit-backed credential CRUD, Clockify package, CI only. Current preview; integration testing pending.
- 0.2: Stateful MCP isolation, verified OAuth provider integration, real two-user database/vault tests, per-user rate limits, audit events without sensitive data.
- 0.3: React/TypeScript portal with separate OAuth client, self-service integration activation, masked credential status, replacement/deletion, user lifecycle and policies.
- 0.4: Versioned skill packages, export/import, reviewed tool descriptions, tool-level read/write enforcement, package signing.
- 0.5: Security review, dependency pinning, vulnerability scanning, backup/rotation, protected deployment via manage.hekert.net.
- 1.0: Optional client-controlled credentials through a self-hosted agent or attested confidential workload, with independently verified threat model. Central hosted mode remains explicitly operator-trusted.

Portal preview: React/TypeScript BFF with server-side OAuth session, credential management, per-integration status. Live OAuth, browser and multi-user integration tests still pending.

HNetManager deployment workflow and Keycloak username registration theme are implemented as staging previews; actual environment/IdP settings and live tests remain external. No SMTP required.

Legacy stateful sessions and optional integration-level tools/call allowlist implemented in preview; audit output contains only integration ID, action class and status. Live upstream tests still required. No stream resumption or multi-replica session store.

CI now provisions disposable PostgreSQL/OpenBao instances with fictitious keys to test credential CRUD, ciphertext-swapping rejection and rotation. Results pending for first run; no live provider is used.
