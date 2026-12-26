### What's changed in v5.3.2

* ci: rehearse domain SDK registration and verify the paired release (#511) (by @patrickleet)

  * ci: rehearse domain SDK registration and guard the paired framework release

  Implements [[tasks/domain-release-bootstrap]]

  * chore: license the domain SDK and bundled UI sources under MIT

  Implements [[tasks/domain-release-bootstrap]]

  * fix(release): recognize SDK registration without a latest tag

  Covers bootstrap-only metadata, empty or malformed responses and rejected identities. Implements [[tasks/domain-release-bootstrap]]


See full diff: [v5.3.1...v5.3.2](https://github.com/hops-ops/distributed/compare/v5.3.1...v5.3.2)
