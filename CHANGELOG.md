### What's changed in v5.3.0

* feat: deploy Distributed production apps with authenticated WebGPU (#507) (by @patrickleet)

  * feat: add GitOps production deployments for Distributed apps

  * fix: listen on IPv6 interfaces in production pods

  * fix: preserve the build checkout boundary for MobPit

  * fix: select both MobPit workspace binaries

  * fix: install Celld esbuild in an isolated prefix

  * fix: promote every new main revision consistently

  * fix: use encrypted mesh for Celld queue relay

  * fix: offer the configured MobPit sign-in provider

  * fix: deploy the resolved worker configuration

  * fix: deploy WebGPU MobPit and coherent production updates

  * fix: resolve the WebGPU client and retain live player stats

  * test: exercise authenticated WebGPU instead of the deleted 2D demo

  * fix: keep WebGPU document lifecycle and authenticated room origin

  * fix: wait for the sealed lifecycle before enabling app commands

  * test: detect WebGPU adapter availability and report startup failures

  * fix: disable native controls during lifecycle startup

  * test: retain auth smoke coverage on software GPU adapters

  * fix: preserve reload fence and renderer startup diagnostics

  * test: recognize device loss on headless software GPUs


See full diff: [v5.2.0...v5.3.0](https://github.com/hops-ops/distributed/compare/v5.2.0...v5.3.0)
