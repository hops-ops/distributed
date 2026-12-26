### What's changed in v5.2.0

* chore: publish npm releases to GitHub Packages (#504) (by @patrickleet)

  Track the release workflow and validation in [[tasks/github-packages-npm]].

* feat: add standalone domain packaging to the Distributed framework (#502) (by @patrickleet)

  * feat: package standalone domains with the Distributed CLI and Svelte SDK

  Release the support crate and SDK alongside the existing framework components. Keep business domain versions outside the framework release. Exercise native archives, role-scoped client selection and staged host edits.

  Refs [[tasks/framework-release-pr-1]]

  * feat(domains): support calendar, saga and document-only package consumers

  Refs [[tasks/live-domain-hosts]]

  * feat(saga): resume forward settlement after a committed transfer

  Refs [[tasks/live-domain-hosts]]

  * feat(packages): preview and test standalone packages

  Refs [[tasks/package-preview]]

  * feat(packages): run live previews and inspect package architecture

  Refs [[tasks/live-package-preview]]

  * fix(preview): show playground responses and accept localhost

  Refs [[tasks/fix-live-preview-idle]]

  * feat(preview): inspect projection definitions and database schema

  Refs [[tasks/preview-rust-and-storage]]

  * feat(preview): inspect compiled package catalogs

  Refs [[tasks/all-package-walkthroughs]]

  * feat(preview): support live package workflows

  Refs [[tasks/live-all-package-workflows]]

  * feat(preview): support multiple live component scenarios

  Refs [[tasks/package-preview-component-coverage]]

  * feat(previews): support structured commands and observer roles

  [[tasks/package-feature-workflows]]

  * feat(previews): support multiple actors and shared workflow state

  [[tasks/package-feature-workflows]]

  * ci: opt in to publishing the support crate and SDK together

  Keep the client going to npm and GitHub Packages until SDK registration and licensing are confirmed. Select both new release targets with RELEASE_DOMAIN_SUPPORT.

  Refs [[rebase-package-tooling-502]]

  * fix(saga): replay compensation decisions and fence recovered dispatches

  Persist the output and decision for each resolved compensation. Only the timed-out single step may resume. Carry the consumed attempt into subsequent unwind IDs with a fresh retry budget.

  Refs [[tasks/package-review-502]]

  * fix(support): validate calendar, rating and shard boundaries

  Refs [[tasks/package-review-502]]

  * fix(sdk): resolve Svelte exports and preserve concurrent confirmations

  Check import and Svelte export conditions, reject stale documents, rewrite template imports and restore focus visibility. Refresh non-live stores and fence stale reads independently of pending patches.

  Refs [[tasks/package-review-502]]

  * fix(cli): lock package edits and verify command-only installations

  Preserve executable scripts and verify the complete staged export map. Expose opt-in native stderr and exercise build, check, pack, verify, local npm installation and host client generation.

  Refs [[tasks/package-review-502]]


See full diff: [v5.1.5...v5.2.0](https://github.com/hops-ops/distributed/compare/v5.1.5...v5.2.0)
