# syntax=docker/dockerfile:1
# A Mob Pit preview: the demo as `examples/game/run.sh mobpit` runs it, in one
# container. Rooms on a single `celld dev` node, the services' gateway in dev
# mode (guest names, no sign-in of its own) and Vite in front, all built from
# the checkout in the build context.
#
# The context is a pull request's tree; this file and the entrypoint come from
# main (.github/workflows/preview-mobpit.yaml), so a branch gets a preview
# without carrying either. The steps are the branch's own: `scripts/celld.sh
# install` for its pinned celld, `run.sh build` for what the page loads.
FROM rust:1.99-trixie AS build
COPY --from=node:24-trixie /usr/local/bin/node /usr/local/bin/node
COPY --from=node:24-trixie /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
RUN ln -s /usr/local/lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm && \
    ln -s /usr/local/lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx && \
    rustup target add wasm32-unknown-unknown && \
    rustup toolchain install 1.100.1 --profile minimal --component rustfmt --component clippy && \
    cargo install worker-build --version 0.8.7 --locked && \
    cargo install wasm-pack --version 0.15.0 --locked
ENV CARGO_PROFILE_DEV_DEBUG=0
WORKDIR /src
COPY . .
# The CLI validates that an external UI resides inside the project checkout.
RUN git init --quiet
RUN CELLD_INSTALL_DIR=/usr/local/bin scripts/celld.sh install
RUN examples/game/run.sh build
RUN examples/game/renderer/build.sh
RUN cargo build --manifest-path examples/game/server/Cargo.toml --bin game-demos && \
    cp examples/game/server/target/debug/game-demos /usr/local/bin/game-demos
# The page is served from the tree (Vite reads the client, the SDK and the
# renderer's assets where they lie); the compilers' output is not needed.
RUN find /src -type d -name target -prune -exec rm -rf {} + && rm -rf /src/.git

FROM node:24-trixie-slim
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl libssl3t64 && \
    apt-get clean && rm -rf /var/lib/apt/lists/* && \
    mkdir /data && chown node:node /data
COPY --from=build /usr/local/bin/celld /usr/local/bin/game-demos /usr/local/bin/
COPY --from=build --chown=node:node /src /src
COPY --from=entrypoint entrypoint.sh /usr/local/bin/mobpit-preview
USER node
ENV MOBPIT_DATA_DIR=/data
EXPOSE 5173
CMD ["/usr/local/bin/mobpit-preview"]
