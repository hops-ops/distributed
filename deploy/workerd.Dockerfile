# syntax=docker/dockerfile:1
# Local/Hops image: the already-built cells Wrangler project served from /app.
# Production uses deploy/Dockerfile target mobpit-cells, which builds the
# worker first. workerd's image is distroless, so wrangler.json is written
# in a Node stage.
ARG WORKERD_IMAGE=docker.io/cloudflare/workerd:1.20261223.1

FROM node:24-trixie-slim AS config
WORKDIR /src
COPY wrangler.jsonc ./wrangler.jsonc
COPY build ./build
COPY workerd-wrangler.mjs ./workerd-wrangler.mjs
ARG ZONE_DEV_SETTINGS=1
ARG ZONE_MAX_PLAYERS=
ARG CELLD_QUEUE_RELAY_MESH=1
ENV ZONE_DEV_SETTINGS=${ZONE_DEV_SETTINGS} \
    ZONE_MAX_PLAYERS=${ZONE_MAX_PLAYERS} \
    CELLD_QUEUE_RELAY_MESH=${CELLD_QUEUE_RELAY_MESH}
RUN node workerd-wrangler.mjs wrangler.jsonc /out/wrangler.json && \
    cp -a build /out/build

FROM ${WORKERD_IMAGE}
COPY --from=config /out/wrangler.json /app/wrangler.json
COPY --from=config /out/build /app/build
