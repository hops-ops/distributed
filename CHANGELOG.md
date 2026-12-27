### What's changed in v5.13.0

* feat(game): preview a pull request's Mob Pit with the preview:mobpit label (#535) (by @patrickleet)

  * feat(game): preview a pull request's Mob Pit with the preview:mobpit label

  A labelled pull request gets its own running Mob Pit on the cluster at
  https://mobpit-pr-<number>.distributed.ops.com.ai, behind the platform
  sign-in, and loses it when the label or the pull request goes.

  - deploy/preview: the demo as `run.sh mobpit` starts it, in one container
    (celld dev, the gateway in dev mode, Vite), built with the branch's own
    steps.
  - preview-mobpit workflow: defined on main, builds the pull request's tree
    and pushes ghcr.io/hops-ops/mobpit-preview:sha-<head>. A change to the
    recipe is built and started from its own branch.
  - examples/game/.gitops/preview: the chart Argo CD's ApplicationSet
    installs per pull request (namespace, pod, fences, route to the sign-in
    router). The ApplicationSet and the router live in
    hops-ops/distributed-prod-env.

  Implements [[tasks/mobpit-preview-environments]]

  * test(game): a player joins a room in the preview image's check

  The check opened the page and read the gateway. It now also joins the
  entrance room through Vite (ticket and WebSocket), the path a browser
  takes behind the sign-in router.

  Implements [[tasks/mobpit-preview-environments]]


See full diff: [v5.12.0...v5.13.0](https://github.com/hops-ops/distributed/compare/v5.12.0...v5.13.0)
