# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["mlx==0.32.5", "numpy==2.2.6"]
# ///
"""Check the rasteriser against a plain numpy one and its gradients against differences.

    uv run vesper/gaussian/check.py
"""

import time

import mlx.core as mx
import numpy as np

import splat

rng = np.random.default_rng(3)
size = (64, 48)
count = 60
mean = rng.uniform(0, 1, (count, 2)) * size
half = rng.normal(size=(count, 2, 2)) * 4
cov = half @ half.transpose(0, 2, 1) + np.eye(2) * 2
form = np.linalg.inv(cov)[:, [0, 0, 1], [0, 1, 1]]
opacity = rng.uniform(0.2, 0.95, count)
color = rng.uniform(0, 1, (count, 3))
z = rng.uniform(1, 2, count)
pairs, starts = splat.bins(mean, cov[:, [0, 0, 1], [0, 1, 1]], z, size)


def plain(mean, form, opacity, color):
    y, x = np.mgrid[: size[1], : size[0]] + 0.5
    image, through = np.zeros((size[1], size[0], 4)), np.ones((size[1], size[0]))
    for g in np.argsort(z):
        dx, dy = x - mean[g, 0], y - mean[g, 1]
        q = form[g, 0] * dx**2 + 2 * form[g, 1] * dx * dy + form[g, 2] * dy**2
        a = np.where(q < splat.REACH, opacity[g] * np.exp(-q / 2), 0) * (through > 1e-3)
        image += (through * a)[..., None] * np.append(color[g], 1)
        through = through * (1 - a)
    return image


values = [mean, form, opacity, color]
inputs = [mx.array(v.astype(np.float32)) for v in values]
image = splat.raster(*inputs, pairs, starts, size)
error = np.abs(np.array(image) - plain(*values)).max()
print(f"forward: largest difference {error:.1e}")
assert error < 1e-4

pull = rng.normal(size=(size[1], size[0], 4))
loss = lambda *a: (splat.raster(*a, pairs, starts, size) * mx.array(pull.astype(np.float32))).sum()
grads = mx.grad(loss, argnums=(0, 1, 2, 3))(*inputs)
for label, slot, step in (("mean", 0, 1e-5), ("form", 1, 1e-7), ("opacity", 2, 1e-6), ("color", 3, 1e-5)):
    ours = np.array(grads[slot]).reshape(-1)
    theirs = np.zeros_like(ours)
    for i in range(len(ours)):
        sides = []
        for sign in (1, -1):
            moved = [v.copy() for v in values]
            moved[slot].reshape(-1)[i] += sign * step
            sides.append((plain(*moved) * pull).sum())
        theirs[i] = (sides[0] - sides[1]) / (2 * step)
    # A pixel crossing the cut-off makes a difference jump, so compare the bulk.
    off = np.abs(ours - theirs) / (np.abs(theirs) + 1e-2 * np.abs(theirs).max())
    print(f"{label}: median relative error {np.median(off):.1e}, 90th percentile {np.percentile(off, 90):.1e}")
    assert np.median(off) < 1e-2

count, size = 250_000, (1536, 1536)
center = mx.array((rng.normal(size=(count, 3)) * [0.25, 0.25, 0.1]).astype(np.float32))
turn = mx.array(rng.normal(size=(count, 4)).astype(np.float32))
scale = mx.array(np.exp(rng.normal(size=(count, 3)) * 0.3 - 6.5).astype(np.float32))
shade = mx.array(rng.uniform(size=(count, 3)).astype(np.float32))
solid = mx.full((count,), 0.8)
world = mx.array(np.array([[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, -2], [0, 0, 0, 1]], np.float32))
total = lambda c, t, s, o, k: splat.render(c, splat.basis(t) * s[:, None], o, k, world, 2800, size).square().mean()
step = mx.value_and_grad(total, argnums=(0, 1, 2, 3, 4))
for _ in range(6):
    start = time.time()
    mx.eval(step(center, turn, scale, solid, shade))
    spent = time.time() - start
print(f"{count} Gaussians at {size[0]} px: {spent * 1000:.0f} ms for a forward and backward pass")
