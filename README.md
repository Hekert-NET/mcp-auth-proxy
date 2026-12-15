# MCP Auth Proxy — multi-user gateway preview

A Rust-based bring-your-own-credential gateway for multiple users and administrator-reviewed Streamable HTTP MCP integrations. **Development preview; do not expose publicly or use with real credentials yet.** The current build is not a production-ready public service.

## Architecture

ChatGPT -> /clockify -> OAuth introspection -> credential lookup -> OpenBao Transit decrypt -> fixed HTTPS upstream MCP. Users share the same integration URL but credentials are keyed by validated issuer + subject + integration. Separate account access tokens with a separate audience and scope manage credentials; invocation tokens cannot update or read credentials. The account API never returns a credential. The catalog (/integrations) exposes only enabled public integration metadata. No user-controlled upstream URLs, deploy routes or administrative secret-reading endpoints. Single issuer; each subject is its own personal tenant, no organization accounts yet.

PostgreSQL stores only ciphertext. OpenBao uses a derived AES-256-GCM key and a distinct derivation context for each issuer/subject/integration tuple. Swapping ciphertext across tenants fails with the correct Transit configuration. This protects a database-only compromise. It does NOT prevent a privileged operator, compromised gateway or vault administrator from accessing plaintext: the service must decrypt to call the upstream. Zeroizing buffers and redacted headers are best-effort, not a guarantee of erasure. User-held keys/attested confidential computing or a user-hosted credential agent require a separate design. Do not market the hosted mode as zero-knowledge or end-to-end encrypted.

## Local/staging configuration

1. Provision a dedicated PostgreSQL database and runtime role, apply migrations/001_credentials.sql with a separate schema owner, grant the runtime role only SELECT/INSERT/UPDATE/DELETE on the credentials table. Require verified TLS (sslmode=verify-full, trusted CA) for remote PostgreSQL. App has no migration permissions. The preview uses application-enforced tenant isolation; database row-level security is a future hardening step.
2. Provision OpenBao over HTTPS, enable transit, and as a separate admin run:
   bao write transit/keys/mcp-credentials type=aes256-gcm96 derived=true exportable=false allow_plaintext_backup=false
   Confirm the actual key configuration before enrolling anyone. Install config/openbao-policy.hcl as a dedicated service policy and issue a short-lived least-privilege token with that policy, not a root token. Token renewal/rotation is currently operator-managed. Keep storage and backup keys separate. See https://openbao.org/docs/next/secrets/transit/.
3. Provision an external OAuth 2.1 authorization server (e.g. Keycloak). Disable public registration initially; use explicitly provisioned human accounts. Configure authorization code + mandatory S256 PKCE, exact registered redirect URIs, no password/implicit grants, no service-account grants. Issue single-audience tokens for https://mcp.example.com/clockify with clockify:invoke and a DIFFERENT account client/audience https://mcp.example.com/account with clockify:credentials. Never give the ChatGPT invocation client account scopes. For every enabled integration register appropriate audience and scope, and assign access to users explicitly. Introspection must return active, iss, sub, aud (one exact resource), scope, exp, token_type=Bearer (nbf optional). Verify this with actual tokens. Provider config and DCR/CIMD are external and not implemented. See https://developers.openai.com/plugins/build/auth.
4. Copy .env.example to .env on the server. Set real URLs and service credentials, or use HNetManager's protected app environment editor. Never commit secrets. Compose does not start PostgreSQL, OpenBao or Keycloak. Direct environment values are supported; file-backed secrets can be configured independently on self-hosted instances.
5. On a trusted staging host run docker compose up -d --build. Reverse proxy TLS, disable SSE buffering, enable body limits, connection limits and rate limits per client/user; pass Origin unchanged. Bind loopback or use a dedicated private Docker network. By default any supplied Origin is denied, except an explicitly configured ALLOWED_ORIGIN. No cookie auth or browser CORS. Keep /account access limited during staging.
6. Obtain a user OAuth account access token via your separately registered account client. Manage only your own credential:
   GET /account/integrations/clockify/credential -> {"connected":true/false}
   PUT /account/integrations/clockify/credential with application/json body {"value":"..."} -> 204
   DELETE /account/integrations/clockify/credential -> 204
   All require Authorization: Bearer <account access token>. Do not paste credentials into chat or shell history. Use a secure HTTP client; or use the optional account portal.
7. Add https://mcp.example.com/clockify as a custom MCP endpoint in ChatGPT with OAuth. Resource metadata: /.well-known/oauth-protected-resource/clockify. Account metadata: /.well-known/oauth-protected-resource/account. Use the invocation client only.

## Optional account portal

React/TypeScript portal at /account, served by Rust. Register a separate confidential OAuth client with authorization code + mandatory S256 PKCE, client_secret_basic, exact redirect https://mcp.example.com/account/callback, no service accounts, single account audience and only permitted credential scopes. The provider must support the resource parameter or equivalent fixed audience mapping and issue stable subjects across clients. Set PORTAL_ENABLED=true and the four commented PORTAL_* settings; set PORTAL_CLIENT_SECRET in the protected server .env. Use docker compose up -d --build. Expose /account and its subpaths over TLS. Preserve Origin; do not log callback query or credential bodies. Browser requests use Secure HttpOnly SameSite=Lax cookies, exact Origin for writes, a custom header, no CORS, and CSP. State is single-use and expires after 5 minutes. Access tokens stay in process memory; sessions expire after 30 minutes or token expiry. Single instance only, no refresh; restart logs users out. Sign-out is local, not provider-wide. Credential status is presence only. UI does not show saved keys. Build locally in portal with npm install and npm run build. Dependency lockfiles, live OAuth/browser tests and security review are mandatory before public deployment.

## Deployment

See [HNetManager deployment](docs/deploy.md) and [login setup](docs/login.md). The optional external identity provider remains separately provisioned.

## Integration packages

The trusted operator supplies a directory of packages; each contains manifest.toml, instructions.md and skills. See integrations/clockify. Only manifests are loaded by the Rust gateway. Skills are available in the repository for manual import, not automatically installed. Package installation is an operator-controlled deployment change, not a user upload. The catalog lists enabled integrations. No arbitrary user-supplied upstream URLs.

## Production gates

- Legacy Streamable HTTP sessions use random gateway IDs bound to subject, integration and encrypted credential revision. Expiry is 30 minutes, single replica, no SSE resumption; verify actual Clockify and ChatGPT behavior. New stateless protocol requests remain supported in preview. Optional manifest integration.allowed_tools restricts tools/call by exact name (absent = upstream permissions, empty list = deny all tool calls); not a complete method-level authorization system and tools/list is not filtered.
- No organization tenancy, per-user tool policies, complete audit trail, automatic secret renewal, key recovery, or attestation yet. Skills are not a security boundary. Existing in-flight calls may finish after a credential is deleted; revoke the upstream key for immediate invalidation. Database backups may retain deleted ciphertext.
- CI includes a disposable PostgreSQL/OpenBao test for credential CRUD, two-user isolation, ciphertext swapping and rotation. Unit tests cover token audience/scope and session ownership. Full HTTP-level two-user, OAuth, upstream and fail-closed integration tests remain required. Test actual ChatGPT OAuth and Clockify discovery/calls. Add dependency/image scanning, commit Cargo.lock and use locked builds, pin Docker base digests, operational rate limits and security review.
- CI does not deploy or publish images and runs on GitHub-hosted runners. The separate HNetManager workflow is manual-only and disabled unless its pre-created protected environment has explicit operator enablement. See docs/deploy.md. Configure protected develop/test/main branches and required reviews/CI in GitHub; these settings are not applied by this code. Promote feature -> develop -> test -> main. Deployment remains manual or via an independently secured deployment manager, only from approved releases. No deploy endpoint exists.

See docs/roadmap.md for milestones and docs/threat-model.md for trust boundaries.
