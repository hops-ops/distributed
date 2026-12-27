### What's changed in v5.13.2

* fix(game): Mob Pit previews build on pull_request and answer on IPv6 (#550) (by @patrickleet)

  * fix(game): the Mob Pit preview answers on IPv6

  The cluster's pods have IPv6 addresses only, and Vite listened on
  0.0.0.0, so neither the kubelet's probes nor the sign-in router could
  reach a preview. Vite now listens on `::`, and the image's check asks
  for the page over IPv6.

  The chart's NetworkPolicy listed IPv4 ranges for egress, which mean
  nothing here. A preview needs no egress but DNS once built, so that is
  all it allows.

  Implements [[tasks/mobpit-preview-environments]]

  * fix(game): build Mob Pit previews on pull_request, test before publishing

  GitHub refuses to start `pull_request_target` workflows on public
  repositories by default, so the label built nothing. The workflow now
  runs on `pull_request`: it builds the pull request merged with its base,
  which still gives a branch behind main the current recipe.

  One job does what two did: build, start the container (page, IPv6,
  gateway, a player joining a room), and publish only if that passed. A
  label for something else no longer cancels a build under way.

  Implements [[tasks/mobpit-preview-environments]]


See full diff: [v5.13.1...v5.13.2](https://github.com/hops-ops/distributed/compare/v5.13.1...v5.13.2)
