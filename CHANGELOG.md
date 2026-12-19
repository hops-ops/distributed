### What's changed in v5.0.1

* chore(ci): keep migration bytes intact and support CLI rebuilds from tags (by @patrickleet)

  Windows checkouts changed SQL line endings and failed the v5.0.0 migration checksum. Keep those files LF on every checkout. Allow read-only archive rebuilds from an existing tag so successful package uploads never have to be repeated.

  Refs [[tasks/v5-cargo-release]]

* chore: Clarify description of Distributed framework (by @patrickleet)

* chore(deps): update dependency publint to v0.3.25 (#278) (by @renovate[bot])

  Co-authored-by: renovate[bot] <29139614+renovate[bot]@users.noreply.github.com>

* :  (by @cursoragent)

* :  (by @patrickleet)


See full diff: [v5.0.0...v5.0.1](https://github.com/hops-ops/distributed/compare/v5.0.0...v5.0.1)
