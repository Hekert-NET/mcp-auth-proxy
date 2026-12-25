FROM caddy:2.11.9-builder-alpine AS caddy-build
RUN mkdir -p /out && unset XCADDY_SETCAP && \
    CGO_ENABLED=0 xcaddy build v2.11.9 --output /out/caddy \
    --with github.com/mholt/caddy-ratelimit@5625512f24f6f59d6f64fb3aafe5eecff0b286db && \
    test -z "$(getcap /out/caddy)"

FROM node:22-bookworm-slim AS portal-build
WORKDIR /portal
COPY portal/package.json portal/build.mjs ./
RUN npm install --no-audit --no-fund
COPY portal/src ./src
RUN npm run build

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
# Dependencies in a layer of their own: they only build again when Cargo.lock changes.
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release --locked && rm -r src
COPY src ./src
# Newer than the placeholder, or cargo would keep that build.
RUN touch src/main.rs && cargo build --release --locked

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl jq openssl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd -g 10001 mcpgateway && useradd -u 10001 -g 10001 -M -s /usr/sbin/nologin mcpgateway
COPY --from=caddy-build /out/caddy /usr/local/bin/caddy
COPY --from=build /src/target/release/mcp-auth-proxy /usr/local/bin/mcp-auth-proxy
COPY integrations /app/integrations
COPY stack /app/stack
COPY migrations /app/migrations
COPY config/openbao-policy.hcl /app/openbao-policy.hcl
COPY config/keycloak/themes /app/keycloak-theme
COPY --from=portal-build /portal/dist /app/portal/dist
ENV PORTAL_ASSETS_DIR=/app/portal/dist
ENV INTEGRATIONS_DIR=/app/integrations
USER 10001:10001
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/mcp-auth-proxy"]
