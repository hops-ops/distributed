# Mob Pit cluster overlay

Packages the Mob Pit Environments need on the machine Cluster:

- `configurations/workerd-stack.yaml`: `WorkerdStack` (Cloudflare workerd +
  optional RustFS), used by each Mob Pit Environment.
- `configurations/celld-stack.yaml`: retained `CelldStack` so the existing
  fleet keeps reconciling until operators retire it. Do not delete this
  package while the CelldStack XR is still applied.

Dependencies (provider-helm, provider-kubernetes, function-auto-ready) are
already part of the machine Cluster, so dependency resolution is skipped
(the AWS S3 provider is only needed for `spec.aws`).

`hops local up` from this checkout layers this directory over the machine
tree; the running Cluster controller then installs it.
