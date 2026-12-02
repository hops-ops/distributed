# e2e-ui coherent application chart

This cluster-development chart renders one Deployment running
`distributed dev` for the complete editable application. The lifecycle owns
the Rust API, SvelteKit UI, generated clients, linked framework JavaScript,
and generation activation. Both Services enter the backend gateway on 8791:
the public UI Service retains port 5180 and the API Service uses 8791. The
gateway forwards UI/auth to same-pod SvelteKit at 127.0.0.1:5180; it never
uses the public UI Service as its upstream. PUBLIC_ORIGIN and Auth.js use
the public UI Service URL, so existing OIDC callbacks stay on that origin.

Hops supplies the source mount or sync delivery. Since hops-cli v0.48.0 the
injected `sourceDelivery.hostPath` is the Environment root, which is this
fixture's directory (`tests/e2e-ui`), while the build needs the repository
around it (the `distributed` crate and `js/`). With hostPath delivery the
chart therefore mounts the containing checkout: hostPath without
`sourceDelivery.checkoutSubpath`, at `/workspace`. Sync delivery copies only
the Environment root to `/workspace`, so it cannot run this fixture with
hops-cli v0.57.1; CI uses hostPath on kind. A Node init container places
the pinned Node/npm toolchain beside the Rust toolchain without a custom local
image. `distributed dev` builds
declared Rust/WASM pures inside the same lifecycle: the image has no
`wasm-pack` on `PATH`, so the CLI installs its pinned version from crates.io on
first need into `$XDG_CACHE_HOME`, an `emptyDir` that survives container
restarts. A new pod compiles it once more (a minute or two). Dependency and framework builds are owned
by `distributed dev`, not by chart shell scripts or a second UI Deployment.

OIDC project, demo humans, and web application resources live in the explicit
`ui/.gitops/test-users` chart. When identity is enabled, this chart consumes
the same generation-specific connection Secret for the API audience and the
UI client credentials.

Platform AuthStack, ProviderConfig, and the shared PSQLCluster stay under the
project `.gitops/local/cluster/` tree. Cloud images belong to the independent
`.gitops/deploy` chart.
