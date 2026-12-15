# MCP Auth Proxy

A small Rust gateway for self-hosted, single-owner Streamable HTTP MCP endpoints. It accepts OAuth access tokens issued by a trusted external authorization server and injects a server-side credential (for example Clockify's x-api-key) when forwarding to a fixed upstream.

**Status: development preview. Do not expose to production until CI, integration tests and an OAuth security review have passed.**

## Architecture

ChatGPT -> HTTPS reverse proxy -> Rust MCP resource server -> HTTPS upstream MCP

ChatGPT authenticates against your OAuth authorization server (e.g. Keycloak). The gateway publishes RFC 9728 resource metadata, challenges unauthenticated callers and validates every request via RFC 7662 token introspection. Active access token, exact issuer, exact owner subject, audience equal to PUBLIC_RESOURCE_URL, required scope and expiry are all mandatory. It forwards only selected protocol headers, never forwards the caller's bearer token, disables outbound redirects and streams upstream responses, including SSE. There is one fixed upstream and one authorized subject per container. Run separate instances for separate users or upstreams; this is not multi-tenant.

## Configure

1. Set up an external OAuth authorization server following https://www.keycloak.org/securing-apps/mcp-authz-server (or another provider with equivalent introspection claims). Use a dedicated realm, disable public self-registration and create only the intended owner.
2. Register a confidential ChatGPT OAuth client with authorization code + mandatory S256 PKCE. Use the exact redirect URI shown by ChatGPT, never a wildcard. Disable password grants, implicit grants and service accounts for that client. Use static client credentials in ChatGPT; DCR/CIMD are optional external-provider capabilities, not implemented in the proxy. The provider must accept the OAuth resource indicator or have a fixed client audience mapping to the precise public MCP URL. See https://developers.openai.com/plugins/build/auth.
3. Create a separate confidential resource/introspection client with permission to introspect the access tokens. Configure the provider's audience mapping and scope (mcp:invoke) so the token is intended for this MCP resource and the introspection response includes active, iss, sub, aud, scope, exp and token_type=Bearer (nbf optional). Configure the resource client to be able to introspect that audience. Verify the actual response; providers vary. Set OAUTH_ALLOWED_SUBJECT to the owner's stable subject claim, not their email.
4. Copy .env.example to .env and set the real non-secret configuration. Create secrets/introspection_secret and secrets/upstream_key on the host. For Compose file-backed secrets, make them readable by container UID 10001, not other host users (e.g. root-owned directory mode 0700, files owned by UID 10001 mode 0400). Never commit the files. Alternatively set the two secret environment variables directly and adapt the compose file.
5. On a trusted host, run docker compose up -d --build. The default mapping binds only to loopback. Place a TLS reverse proxy in front; allow /mcp and /.well-known/oauth-protected-resource (including /mcp suffix) and disable buffering for SSE. Set a suitable read timeout and rate limits. If the reverse proxy is itself a container, use a dedicated private Docker network instead of exposing the port on all interfaces.
6. In ChatGPT add a custom MCP server with URL equal to PUBLIC_RESOURCE_URL, OAuth authentication, and the static client ID and secret from step 2. Grant the required scope. Use the provider's authorization/token endpoints if requested. Do not enter the Clockify API key here.

The proxy must receive the original Origin header, if present. By default browser-origin requests are denied; for a trusted client that sends an Origin, set ALLOWED_ORIGIN to its exact HTTPS origin. No browser CORS support is provided. Requests without Origin still require OAuth. For a non-Clockify upstream set UPSTREAM_URL, UPSTREAM_HEADER_NAME and the associated secret; Authorization values may contain a Bearer prefix.

## Deployment and security

No workflow deploys, publishes images, accesses production credentials or uses self-hosted runners. CI runs only on GitHub-hosted runners with read-only repository permissions and no secrets. There is no deploy endpoint. A production deployment must be initiated by an authenticated administrator on the target server (or through a separately protected deployment manager), using reviewed release commits, not arbitrary PR refs. Public contributors may fork and run their own deployment, never yours.

Protect main, test and develop with required review and successful CI. Promotion: feature -> develop -> test -> main. Configure these rules in GitHub; they are not established by this repository. Do not enable pull_request_target workflows with untrusted code or attach deployment credentials to CI.

Before production: review the OAuth provider configuration, verify real ChatGPT sign-in and Clockify discovery/tool calls, exercise SSE/reconnection and denial cases, generate and commit Cargo.lock and use locked builds, pin Docker base images by digest, run dependency/image vulnerability scanning, and configure reverse-proxy rate limiting and network isolation. The current proxy is a development preview with unit tests but no live integration test. Health endpoint is liveness only; it does not test upstream credentials. Streams are limited to 10 minutes; token validity is checked at the start of each request, not continuously during a stream. Rotate credentials independently of releases.

## Development

Run cargo test and cargo clippy. Docker builds the release binary without root runtime privileges.
