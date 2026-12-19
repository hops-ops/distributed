### What's changed in v5.1.2

* chore(deps): update dependency @types/node to v24.19.5 (#279) (by @renovate[bot])

  Co-authored-by: renovate[bot] <29139614+renovate[bot]@users.noreply.github.com>

* build(deps): bump rustls in /tests/gateway-native (#435) (by @dependabot[bot])

  Bumps [rustls](https://github.com/rustls/rustls) from 0.23.43 to 0.23.49.
  - [Release notes](https://github.com/rustls/rustls/releases)
  - [Changelog](https://github.com/rustls/rustls/blob/main/CHANGELOG.md)
  - [Commits](https://github.com/rustls/rustls/compare/v/0.23.43...v/0.23.49)

  ---
  updated-dependencies:
  - dependency-name: rustls
    dependency-version: 0.23.49
    dependency-type: indirect
  ...

  Signed-off-by: dependabot[bot] <support@github.com>
  Co-authored-by: dependabot[bot] <49699333+dependabot[bot]@users.noreply.github.com>

* chore(deps): adopt TypeScript 7.1.2 in js-client (#453) (by @patrickleet)

  Co-authored-by: Patrick Lee Scott <patrick@patrickleescott.com>

* chore(deps): update dependency cargo-llvm-cov to v0.9.4 (#479) (by @renovate[bot])

  Co-authored-by: renovate[bot] <29139614+renovate[bot]@users.noreply.github.com>

* chore(deps): bump devalue from 5.8.1 to 5.9.4 in /tests/e2e-ui/ui (#483) (by @dependabot[bot])

  Bumps [devalue](https://github.com/sveltejs/devalue) from 5.8.1 to 5.9.4.
  - [Release notes](https://github.com/sveltejs/devalue/releases)
  - [Changelog](https://github.com/sveltejs/devalue/blob/main/CHANGELOG.md)
  - [Commits](https://github.com/sveltejs/devalue/compare/v5.8.1...v5.9.4)

  ---
  updated-dependencies:
  - dependency-name: devalue
    dependency-version: 5.9.4
    dependency-type: indirect
  ...

  Signed-off-by: dependabot[bot] <support@github.com>
  Co-authored-by: dependabot[bot] <49699333+dependabot[bot]@users.noreply.github.com>

* chore(deps): bump vite from 6.4.3 to 6.4.6 in /tests/gateway-auth (#486) (by @dependabot[bot])

  Bumps [vite](https://github.com/vitejs/vite/tree/HEAD/packages/vite) from 6.4.3 to 6.4.6.
  - [Release notes](https://github.com/vitejs/vite/releases)
  - [Changelog](https://github.com/vitejs/vite/blob/v6.4.6/packages/vite/CHANGELOG.md)
  - [Commits](https://github.com/vitejs/vite/commits/v6.4.6/packages/vite)

  ---
  updated-dependencies:
  - dependency-name: vite
    dependency-version: 6.4.6
    dependency-type: direct:production
  ...

  Signed-off-by: dependabot[bot] <support@github.com>
  Co-authored-by: dependabot[bot] <49699333+dependabot[bot]@users.noreply.github.com>

* ci: select affected PR suites and reuse verified checks on main (#489) (by @patrickleet)

  * ci: select affected PR suites and reuse verified checks on main

  Implements [[tasks/ci-change-aware-pr]]

  * test(cli): publish lifecycle recovery edits atomically

  A truncated watched file can survive debounce and reach preparation before the fixed input arrives. Rename each staged save into place so the recovery test observes exactly one change per edit.

  Refs [[tasks/ci-change-aware-pr]]


See full diff: [v5.1.1...v5.1.2](https://github.com/hops-ops/distributed/compare/v5.1.1...v5.1.2)
