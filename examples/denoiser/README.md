# Denoiser demo

Three panels of the same analytic scene: one-ray noisy input, the
`distributed_game_denoiser` output, and a many-ray reference. The camera
orbits and a sphere moves, so trails and flicker are visible.

```sh
./run.sh serve    # http://localhost:8788/web/
./run.sh test     # headless Chrome: PSNR, flicker, TypeScript parity
./run.sh bench    # 1080p native timing; prints the adapter name
```

`?signal=reflections` switches the signal. GPU times from a software
adapter are labelled and are not real-GPU measurements. On a MacBook,
`./run.sh bench` uses Metal.
