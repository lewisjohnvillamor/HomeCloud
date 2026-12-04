# The HomeCloud web app: the Next.js server, built self-contained so the
# image carries no node_modules. It serves the interface and passes /api
# and /health through to the API container, so the browser talks to one
# origin.
#
# Build from the repository root:
#   docker build -f docker/web.Dockerfile -t homecloud-web .

ARG NODE_VERSION=22
ARG DEBIAN_RELEASE=trixie

FROM node:${NODE_VERSION}-${DEBIAN_RELEASE}-slim AS build

RUN corepack enable
WORKDIR /src

COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY apps/web/package.json ./apps/web/
RUN --mount=type=cache,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile --filter @homecloud/web...

COPY apps/web ./apps/web

# Where the web server finds the API. Read when the app is built, not when
# it starts: Next compiles the proxy rules into the build. "api" is the
# service name in deploy/compose.yml.
ARG HOMECLOUD_API_ORIGIN=http://api:8080
ENV HOMECLOUD_API_ORIGIN=${HOMECLOUD_API_ORIGIN} \
    HOMECLOUD_STANDALONE=1 \
    NEXT_TELEMETRY_DISABLED=1
RUN pnpm --filter @homecloud/web build

# --- Runtime -----------------------------------------------------------------
FROM node:${NODE_VERSION}-${DEBIAN_RELEASE}-slim

WORKDIR /app
ENV NODE_ENV=production \
    NEXT_TELEMETRY_DISABLED=1 \
    HOSTNAME=0.0.0.0 \
    PORT=3000

COPY --from=build --chown=node /src/apps/web/.next/standalone ./
COPY --from=build --chown=node /src/apps/web/.next/static ./apps/web/.next/static

USER node
EXPOSE 3000
HEALTHCHECK --interval=15s --timeout=5s --start-period=20s --retries=5 \
  CMD node -e "fetch('http://127.0.0.1:3000/').then(r=>process.exit(r.ok?0:1)).catch(()=>process.exit(1))"

CMD ["node", "apps/web/server.js"]
