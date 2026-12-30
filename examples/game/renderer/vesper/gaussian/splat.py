"""A differentiable Gaussian rasteriser for Apple silicon.

Each 16-pixel tile keeps its own list of Gaussians, nearest first, and every
pixel composites that list front to back. The backward pass walks the same
list from the back, so no per-pixel state is stored between the two.
"""

import mlx.core as mx
import numpy as np

TILE = 16
# Exponent where a Gaussian is cut off: 3.3 standard deviations.
REACH = 11.0
# Variance in pixels of the box a pixel integrates over.
PIXEL = 0.1

SHARED = """
inline float weight(uint g, float2 at, const device float* mean, const device float* form,
                    const device float* opacity, thread float2& d) {
    d = at - float2(mean[2 * g], mean[2 * g + 1]);
    float q = form[3 * g] * d.x * d.x + 2 * form[3 * g + 1] * d.x * d.y + form[3 * g + 2] * d.y * d.y;
    return q < REACH ? min(opacity[g], 0.999f) * exp(-0.5f * q) : 0.0f;
}
""".replace("REACH", f"{REACH}f")

draw = mx.fast.metal_kernel(
    name="splat_draw",
    input_names=["mean", "form", "opacity", "color", "pairs", "starts", "across"],
    output_names=["image"],
    header=SHARED,
    source="""
        uint2 p = thread_position_in_grid.xy;
        uint tile = (p.y / 16) * across + p.x / 16;
        float2 at = float2(p) + 0.5f, d;
        float4 sum = 0;
        float through = 1;
        for (int i = starts[tile]; i < starts[tile + 1] && through > 1e-3f; i++) {
            uint g = pairs[i];
            float a = weight(g, at, mean, form, opacity, d);
            sum += through * a * float4(color[3 * g], color[3 * g + 1], color[3 * g + 2], 1);
            through *= 1 - a;
        }
        uint o = 4 * (p.y * threads_per_grid.x + p.x);
        for (uint c = 0; c < 4; c++) image[o + c] = sum[c];
    """,
)

# One SIMD group walks one tile's list in step, so its 32 pixels add up their
# share of a Gaussian's gradient before anything touches shared memory.
back = mx.fast.metal_kernel(
    name="splat_back",
    input_names=["mean", "form", "opacity", "color", "pairs", "starts", "across", "pull"],
    output_names=["grad"],
    header=SHARED,
    atomic_outputs=True,
    source="""
        uint2 p = thread_position_in_grid.xy;
        uint tile = (p.y / 16) * across + p.x / 16;
        float2 at = float2(p) + 0.5f, d;
        uint o = 4 * (p.y * threads_per_grid.x + p.x);
        float4 g4 = float4(pull[o], pull[o + 1], pull[o + 2], pull[o + 3]);
        int first = starts[tile], stop = first;
        float through = 1;
        for (; stop < starts[tile + 1] && through > 1e-3f; stop++)
            through *= 1 - weight(pairs[stop], at, mean, form, opacity, d);
        float4 behind = 0;
        for (int i = simd_max(stop) - 1; i >= first; i--) {
            uint g = pairs[i];
            float a = i < stop ? weight(g, at, mean, form, opacity, d) : 0.0f;
            float4 c = float4(color[3 * g], color[3 * g + 1], color[3 * g + 2], 1);
            through /= 1 - a;
            float lift = through * dot(g4, c - behind);
            behind = mix(behind, c, a);
            float dq = -0.5f * a * lift;
            float2 m = float2(form[3 * g] * d.x + form[3 * g + 1] * d.y, form[3 * g + 1] * d.x + form[3 * g + 2] * d.y);
            float4 one = a > 0 ? float4(-2 * dq * m, dq * d.x * d.x, 2 * dq * d.x * d.y) : float4(0);
            float4 two = a > 0 ? float4(dq * d.y * d.y, lift * a / max(opacity[g], 1e-6f), 0, 0) : float4(0);
            two.zw = through * a * g4.xy;
            float blue = through * a * g4.z;
            one = simd_sum(one);
            two = simd_sum(two);
            blue = simd_sum(blue);
            if (simd_is_first() && (any(one != 0) || any(two != 0) || blue != 0)) {
                for (uint k = 0; k < 4; k++) {
                    atomic_fetch_add_explicit(&grad[9 * g + k], one[k], memory_order_relaxed);
                    atomic_fetch_add_explicit(&grad[9 * g + 4 + k], two[k], memory_order_relaxed);
                }
                atomic_fetch_add_explicit(&grad[9 * g + 8], blue, memory_order_relaxed);
            }
        }
    """,
)


def bins(mean, cov, z, size):
    """The Gaussians over each tile, nearest first. numpy in, two index arrays out."""
    width, height = size
    across, down = width // TILE, height // TILE
    reach = np.sqrt(REACH * np.maximum(cov[:, [0, 2]], 1e-8))
    low = np.floor((mean - reach) / TILE)
    high = np.floor((mean + reach) / TILE)
    shown = (z > 0.05) & (high >= 0).all(1) & (low[:, 0] < across) & (low[:, 1] < down) & np.isfinite(reach).all(1)
    order = np.flatnonzero(shown)
    order = order[np.argsort(z[order], kind="stable")]
    x0, y0 = np.maximum(low[order], 0).astype(np.int64).T
    x1 = np.minimum(high[order, 0], across - 1).astype(np.int64)
    y1 = np.minimum(high[order, 1], down - 1).astype(np.int64)
    wide = x1 - x0 + 1
    count = wide * (y1 - y0 + 1)
    who = np.repeat(np.arange(len(order)), count)
    nth = np.arange(count.sum()) - np.repeat(np.cumsum(count) - count, count)
    tile = (y0[who] + nth // wide[who]) * across + x0[who] + nth % wide[who]
    # Stable on a list already sorted by depth. 16-bit keys take a radix sort.
    assert across * down <= 65536
    place = np.argsort(tile.astype(np.uint16), kind="stable")
    starts = np.concatenate([[0], np.cumsum(np.bincount(tile, minlength=across * down))])
    return mx.array(order[who[place]].astype(np.uint32)), mx.array(starts.astype(np.int32))


def raster(mean, form, opacity, color, pairs, starts, size):
    """Premultiplied RGB and coverage, height x width x 4."""
    width, height = size
    across = mx.array(width // TILE, mx.uint32)
    run = dict(grid=(width, height, 1), threadgroup=(TILE, TILE, 1), output_dtypes=[mx.float32])

    @mx.custom_function
    def go(mean, form, opacity, color):
        return draw(inputs=[mean, form, opacity, color, pairs, starts, across], output_shapes=[(height, width, 4)], **run)[0]

    @go.vjp
    def pull(primals, cotangent, output):
        grad = back(
            inputs=[*primals, pairs, starts, across, cotangent],
            output_shapes=[(primals[0].shape[0], 9)],
            init_value=0,
            **run,
        )[0]
        return grad[:, :2], grad[:, 2:5], grad[:, 5], grad[:, 6:]

    return go(mean, form, opacity, color)


def project(center, axes, world, focal, middle):
    """Screen mean, covariance (xx, xy, yy) and distance of world Gaussians.

    axes: N x 3 x 3, columns are the scaled principal axes. middle: the pixel
    the camera looks at.
    """
    turn, shift = world[:3, :3], world[:3, 3]
    local = center @ turn.T + shift
    x, y, z = local[:, 0], local[:, 1], -local[:, 2]
    k = focal / mx.maximum(z, 1e-3)
    mean = mx.stack([middle[0] + k * x, middle[1] - k * y], axis=1)
    inside = turn @ axes
    # Rows of the perspective Jacobian times the axes.
    u = k[:, None] * (inside[:, 0] + (x / z)[:, None] * inside[:, 2])
    v = -k[:, None] * (inside[:, 1] + (y / z)[:, None] * inside[:, 2])
    return mean, mx.stack([(u * u).sum(1), (u * v).sum(1), (v * v).sum(1)], axis=1), z


def render(center, axes, opacity, color, world, focal, size, middle=None):
    """Draw world Gaussians. Returns premultiplied RGB and coverage.

    middle: the pixel the camera looks at, for a picture cut out of a larger one.
    """
    mean, cov, z = project(center, axes, world, focal, middle or (size[0] / 2, size[1] / 2))
    # A pixel is an area: widen thin Gaussians to it and thin them out by as
    # much, so one fit serves a close view and a distant one.
    solid = mx.maximum(cov[:, 0] * cov[:, 2] - cov[:, 1] ** 2, 0)
    xx, xy, yy = cov[:, 0] + PIXEL, cov[:, 1], cov[:, 2] + PIXEL
    det = xx * yy - xy * xy
    form = mx.stack([yy / det, -xy / det, xx / det], axis=1)
    opacity = opacity * mx.sqrt(solid / det + 1e-8)
    held = mx.stop_gradient(mx.stack([xx, xy, yy], axis=1))
    mx.eval(mean, held, z)
    pairs, starts = bins(np.array(mean), np.array(held), np.array(z), size)
    return raster(mean, form, opacity, color, pairs, starts, size)


def basis(quaternion):
    q = quaternion / mx.linalg.norm(quaternion, axis=1, keepdims=True)
    w, x, y, z = q[:, 0], q[:, 1], q[:, 2], q[:, 3]
    rows = [
        1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y),
        2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x),
        2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y),
    ]  # fmt: skip
    return mx.stack(rows, axis=1).reshape(-1, 3, 3)
