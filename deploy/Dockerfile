# syntax=docker/dockerfile:1
FROM rust:1.99-trixie AS tooling
COPY --from=node:24-trixie /usr/local/bin/node /usr/local/bin/node
COPY --from=node:24-trixie /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
RUN ln -s /usr/local/lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm && \
    ln -s /usr/local/lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx && \
    rustup target add wasm32-unknown-unknown
ENV CARGO_TARGET_DIR=/src/target CARGO_BUILD_JOBS=4 CARGO_PROFILE_DEV_DEBUG=0
WORKDIR /src
COPY . .
# The CLI validates that an external UI resides inside the project checkout.
RUN git init --quiet
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/usr/local/cargo/git --mount=type=cache,id=/cargo-target,target=/src/target \
    cargo build --locked -p distributed_cli --bin distributed

FROM tooling AS e2e-build
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/usr/local/cargo/git --mount=type=cache,id=/cargo-target,target=/src/target \
    cargo run --locked -p distributed_cli --bin distributed -- build tests/e2e-ui && \
    cargo build --locked --release --manifest-path tests/e2e-ui/Cargo.toml --bin e2e-ui && \
    mkdir -p /artifact && cp /src/target/release/e2e-ui /artifact/e2e-ui && \
    cp -a tests/e2e-ui/ui/build /artifact/build && \
    cp tests/e2e-ui/ui/package.json /artifact/package.json && \
    cp -a tests/e2e-ui/ui/node_modules /artifact/node_modules && \
    if [ -L /artifact/node_modules/@hops-ops/distributed ]; then unlink /artifact/node_modules/@hops-ops/distributed; mkdir -p /artifact/node_modules/@hops-ops/distributed; cp -a /src/js/dist /src/js/package.json /artifact/node_modules/@hops-ops/distributed/; fi

FROM node:24-trixie-slim AS e2e-ui
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3t64 && apt-get clean
COPY --from=e2e-build /artifact/ /app/
ENV HOST=0.0.0.0 PORT=5180 NODE_ENV=production
EXPOSE 5180 8791
CMD ["/app/e2e-ui"]

FROM tooling AS mobpit-build
ARG PREBUILT_WEBGPU=0
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/usr/local/cargo/git --mount=type=cache,id=/cargo-target,target=/src/target \
    if [ "$PREBUILT_WEBGPU" = 1 ]; then test -s examples/game/sveltekit/static/mobpit-renderer/mobpit_renderer_bg.wasm; \
    else rustup toolchain install 1.100.1 --profile minimal --component rustfmt --component clippy && \
    cargo install wasm-pack --version 0.15.0 --locked && examples/game/renderer/build.sh; fi
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/usr/local/cargo/git --mount=type=cache,id=/cargo-target,target=/src/target \
    npm ci --prefix distributed_game_babylon --no-audit --no-fund && \
    npm ci --prefix examples/game/client --no-audit --no-fund && \
    cargo run --locked -p distributed_cli --bin distributed -- build examples/game/server && \
    cargo build --locked --release --manifest-path examples/game/server/Cargo.toml -p game_demos -p mobpit_service --bin game-demos --bin mobpit-service && \
    mkdir -p /artifact && cp /src/target/release/game-demos /src/target/release/mobpit-service /artifact/ && \
    cp -a examples/game/sveltekit/build /artifact/build && \
    cp examples/game/sveltekit/package.json /artifact/package.json && \
    cp -a examples/game/sveltekit/node_modules /artifact/node_modules && \
    if [ -L /artifact/node_modules/@hops-ops/distributed ]; then unlink /artifact/node_modules/@hops-ops/distributed; mkdir -p /artifact/node_modules/@hops-ops/distributed; cp -a /src/js/dist /src/js/package.json /artifact/node_modules/@hops-ops/distributed/; fi

FROM node:24-trixie-slim AS mobpit
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3t64 && apt-get clean
COPY --from=mobpit-build /artifact/ /app/
ENV HOST=0.0.0.0 PORT=5180 NODE_ENV=production
EXPOSE 5180 2567 8791
CMD ["/app/game-demos", "mobpit", "--host", "0.0.0.0", "--port", "2567"]

# Cells Wrangler project served by WorkerdStack from /app (no_bundle).
FROM tooling AS cells-build
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/usr/local/cargo/git --mount=type=cache,id=/cargo-target,target=/src/target \
    cargo install worker-build --version 0.8.7 --locked && \
    cd examples/game/cells && worker-build --release
FROM node:24-trixie-slim AS mobpit-cells-config
WORKDIR /src
COPY --from=cells-build /src/examples/game/cells/build ./build
COPY --from=cells-build /src/examples/game/cells/wrangler.jsonc ./wrangler.jsonc
COPY deploy/workerd-wrangler.mjs ./workerd-wrangler.mjs
ENV ZONE_DEV_SETTINGS=0 CELLD_QUEUE_RELAY_MESH=1
RUN node workerd-wrangler.mjs wrangler.jsonc /out/wrangler.json && \
    cp -a build /out/build
FROM docker.io/cloudflare/workerd:1.20261223.1 AS mobpit-cells
COPY --from=mobpit-cells-config /out/wrangler.json /app/wrangler.json
COPY --from=mobpit-cells-config /out/build /app/build
