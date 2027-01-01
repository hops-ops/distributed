# Local application gateway Worker

This isolated workers-rs fixture mounts the framework gateway and a **separate**
`DeliveryCoordinator` Durable Object. It does not host commands, projectors, SQL,
or aggregate cells. No Cloudflare account, deployment, or remote resources are
used by its tests. See [the adapter guide](../../docs/gateway/worker.md).

Install Node 24, a current stable Rust toolchain with `wasm32-unknown-unknown`,
and `cargo install worker-build --version 0.8.5 --locked`. From the repository:

```sh
npm ci --prefix tests/gateway-worker
npm ci --prefix tests/gateway-auth
npm exec --prefix tests/gateway-auth -- playwright install chromium
python3 tests/gateway-worker/check_dependencies.py
cargo check --manifest-path tests/gateway-worker/Cargo.toml --locked --target wasm32-unknown-unknown
node tests/gateway-worker/proxy-runtime.mjs
node tests/gateway-worker/run.mjs
cargo test --no-default-features --features gateway-graphql-native,sqlite --test graphql graphql_query_protocol::worker_ -- --ignored --nocapture --test-threads=1
GATEWAY_REVIEW=worker cargo test --no-default-features --features gateway-graphql-native,sqlite --test graphql sqlite::gateway_review::
```

Run these runtime commands sequentially: worker-build writes one generated
bundle. `RUSTUP_TOOLCHAIN` is passed into the isolated build environment; real
application credential files are never loaded. Lockfiles pin workers-rs 0.8.5,
Wrangler 4.129.0, Miniflare 5.20260903.0-alpha, workerd 1.20260903.1, and ws 8.21.3.

The Rust tests start actual GraphQL engines and SQLite projection stores, then
launch Node clients against workerd. They count origin validations, actual
projection SQL, and actual live producers. Query tests cover 100 consumers,
current private hits, external SQL without an invalidation feed, restart, two
separate ingress Wasm isolates using one selected DO, and explicit ingress
AbortSignal cancellation. `fallback-runtime.mjs` checks that a request that
cannot share (a stale freshness context, a full registry) runs alone and gets
what it gets with delivery off. Live tests cover 100 real JWT-authenticated sockets,
subject isolation, projection commit fanout, proof-only updates, bounded slow
consumers, old-cursor handoff, retention gaps, expiry/reconnect, last-leave
teardown, two ingress isolates and coordinator restart.

`GATEWAY_REVIEW=worker` puts this Worker (`serve.mjs`) where the review of the
relayed differences has the native gateway otherwise, which every run of the
`graphql` tests has: clients of both kinds, an origin whose frames are harmed on
the way, credentials that expire, and after each step what a query says.

The proxy runner uses actual HTTP streams and text/binary WebSockets. The auth
runner reuses the production SvelteKit/Auth.js browser lifecycle fixture and
checks secure cookie attributes separately. Artifacts under `artifacts/` are
ignored. Fixture-only `/__coordinators`, origin control routes and distributor
cancellation headers are test instrumentation; the framework mounts none of
them.

The runners use Miniflare's explicit module manifest and v4-option converter for
its pinned v5 API, with the settings of `wrangler.jsonc`. A direct workerd
listening socket avoids making the development proxy of `wrangler dev` part of
the gateway contract. That proxy keeps connections to the Worker, and answers 500
when it takes one that was idle for five seconds, just as workerd closes it. Plain HTTP disconnects
before response headers did not trigger Request.signal in this local runtime;
the configured operation deadline remains the cleanup bound. The explicit
AbortSignal test proves propagation through service bindings into the DO, and
response-stream cancellation and WebSocket teardown are tested separately.
