# syntax=docker/dockerfile:1
#
# Fanout Hub image: Rust server + prebuilt admin SPA (served at /) and mobile PWA (served at /m).
# Build context is the repository root:
#   docker build -f hub/Dockerfile -t fanout-hub .

# ---------------------------------------------------------------------------
# Stage 1: admin UI and mobile PWA (Vite) -> /src/apps/admin/dist, /src/apps/mobile/dist
# ---------------------------------------------------------------------------
FROM node:26-bookworm-slim AS web
ARG PNPM_VERSION=12.3.4
ENV PNPM_HOME=/pnpm \
    PATH=/pnpm:$PATH \
    CI=true
RUN npm install -g pnpm@${PNPM_VERSION}
WORKDIR /src

# Manifests first so the dependency layer is cached independently of the sources.
# All workspace package.json files are copied so pnpm sees the same importers as the lockfile.
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY apps/admin/package.json apps/admin/
COPY apps/mobile/package.json apps/mobile/
COPY apps/studio/package.json apps/studio/
COPY packages/ui/package.json packages/ui/
RUN --mount=type=cache,id=pnpm-store,target=/pnpm/store \
    pnpm install --frozen-lockfile --filter "@fanout/admin..." --filter "@fanout/mobile..."

COPY packages/ui packages/ui
COPY apps/admin apps/admin
COPY apps/mobile apps/mobile
RUN pnpm --filter @fanout/admin build && pnpm --filter @fanout/mobile build

# ---------------------------------------------------------------------------
# Stage 2: fanout-hub (release)
# ---------------------------------------------------------------------------
FROM rust:1-bookworm AS hub
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY hub hub
# The workspace also contains the Tauri desktop app (apps/studio/src-tauri), which needs
# WebKit/GTK and is not part of the deployment. Restrict the workspace to the Hub.
RUN sed -i -E 's/^members[[:space:]]*=.*$/members = ["hub"]/' Cargo.toml \
    && grep -q '^members = \["hub"\]$' Cargo.toml
RUN --mount=type=cache,id=cargo-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=cargo-git,target=/usr/local/cargo/git \
    --mount=type=cache,id=fanout-hub-target,target=/src/target \
    cargo build --release -p fanout-hub \
    && install -D -m 0755 target/release/fanout-hub /out/fanout-hub

# ---------------------------------------------------------------------------
# Stage 3: runtime
# ---------------------------------------------------------------------------
FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 fanout \
    && useradd --system --uid 10001 --gid fanout --home-dir /app --shell /usr/sbin/nologin fanout

WORKDIR /app
COPY --from=hub /out/fanout-hub /usr/local/bin/fanout-hub
COPY --from=web /src/apps/admin/dist /app/admin
COPY --from=web /src/apps/mobile/dist /app/mobile

ENV ADMIN_DIR=/app/admin \
    MOBILE_DIR=/app/mobile \
    BIND_ADDR=0.0.0.0:8080 \
    RUST_LOG=info,sqlx=warn,tower_http=info

USER fanout:fanout
EXPOSE 8080
# The Hub shuts down gracefully on Ctrl-C (SIGINT).
STOPSIGNAL SIGINT
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD curl -fsS -o /dev/null http://127.0.0.1:8080/health || exit 1

ENTRYPOINT ["/usr/local/bin/fanout-hub"]
