"""Many photographs of one surface to one map without the light they were taken in.

A view gives each texel a colour. Views of the same texel differ by the light of
the shoot, by exposure and by what the painter made up. All of that is smooth
over the surface, and pores and threads are not, so the two are treated apart:

1. Light. In logarithms a colour is what the surface is, plus the light on it.
   The light is a smooth function of the way the surface faces: towards the
   camera, whose light moves with it, and in the room. The part that moves with
   the camera follows from texels that several views saw. The part that every
   view agrees on does not: it is what the colour of the finished map still has
   to do with the way it faces, on the grounds that a cheek or a sleeve is not
   dyed by its direction.
2. Tone. What is left of the difference is blended over centimetres.
3. Detail. The view that sees a patch best gives it all that is finer, since an
   average of views a pixel apart has no pores. Views hand over within millimetres.
   Beside a nose one stops where the next begins, and they do not agree there. So a
   view gives how a texel differs from its neighbours and not its colour, and the map
   is the one that has these differences and the tone: no edge is left between views.
"""

import cv2
import numpy as np
from scipy.fft import dctn, idctn

np.seterr(divide="ignore", over="ignore", invalid="ignore")
COARSE = 256  # texels along the map the light is solved on
TONE = 85  # the blur that parts tone from detail, as a share of the map: about 12 mm
DARK = 3 / 255
RIM = 1 / 340  # what the edge of a view loses before the gap beside it is filled, as a share of the map


def logs(image):
    """sRGB, 0 to 255, to the logarithm of linear light."""
    return 2.2 * np.log(np.maximum(image.astype(np.float32) / 255, DARK))


def srgb(value):
    return np.clip(np.exp(value / 2.2) * 255, 0, 255)


def basis(n):
    """Second-order harmonics of a direction: all that a matt surface shows of its light."""
    x, y, z = n[..., 0], n[..., 1], n[..., 2]
    return np.stack([np.ones_like(x), x, y, z, x * y, x * z, y * z, x * x - y * y, 3 * z * z - 1], -1)


def solve(cells, turns, count):
    """The light of each view, 9 numbers a channel, that makes views agree on their texels.

    cells: per view its texels, their log colours, normals in the room and weights.
    turns: per view the rotation from the room to its camera.
    """
    views = len(cells)
    size = 9 * views
    left, right, total = np.zeros((size, size)), np.zeros((size, 3)), np.zeros(count)
    for texel, _, _, weight in cells:
        np.add.at(total, texel, weight)
    rows = []
    for (texel, color, normal, weight), turn in zip(cells, turns):
        rows.append((np.full(count, -1), basis(normal @ turn.T), color, weight))
        rows[-1][0][texel] = np.arange(len(texel))
    for i in range(views):
        at, light, color, weight = rows[i]
        mine = slice(9 * i, 9 * i + 9)
        left[mine, mine] += (light * weight[:, None]).T @ light
        right[mine] += (light * weight[:, None]).T @ color
        for j in range(views):
            other, light2, color2, weight2 = rows[j]
            both = np.flatnonzero((at >= 0) & (other >= 0))
            a, b = at[both], other[both]
            share = (weight[a] * weight2[b] / total[both])[:, None]
            left[mine, 9 * j : 9 * j + 9] -= (light[a] * share).T @ light2[b]
            right[mine] -= (light[a] * share).T @ color2[b]
    # Views that share few texels say little about their light. Then it is none.
    scale = max(np.trace(left) / size, 1e-9)
    left += np.diag(np.tile([1e-4, *[0.03] * 8], views)) * scale
    return np.linalg.solve(left, right).reshape(views, 9, 3)


def common(color, normal, weight):
    """The light that all views share, from what the colour has to do with the direction."""
    light = basis(normal)
    trust = weight.copy()
    for _ in range(12):
        left = (light * trust[:, None]).T @ light + np.diag([0, *[0.02] * 8]) * trust.sum()
        fit = np.linalg.solve(left, (light * trust[:, None]).T @ color)
        # Hair, lips and seams are darker than what they are on and no part of it.
        off = (color - light @ fit).mean(1)
        trust = weight / (1 + (off / 0.12) ** 2)
    fit[0] = 0
    return fit


def splat(at, size, values):
    """Sums of values on the four texels around each coordinate."""
    x, y = at[0] * size - 0.5, at[1] * size - 0.5
    left, top = np.floor(x).astype(np.int64), np.floor(y).astype(np.int64)
    out = np.zeros((size * size, values.shape[1]), np.float32)
    for dx, dy in ((0, 0), (1, 0), (0, 1), (1, 1)):
        share = np.abs(1 - dx - (x - left)) * np.abs(1 - dy - (y - top))
        texel = np.clip(top + dy, 0, size - 1) * size + np.clip(left + dx, 0, size - 1)
        for k in range(values.shape[1]):
            out[:, k] += np.bincount(texel, values[:, k] * share, size * size).astype(np.float32)
    return out.reshape(size, size, -1)


def blur(a, sigma):
    """A map that unrolls a trunk or a head closes again at its sides."""
    pad = int(3 * sigma)
    return cv2.GaussianBlur(cv2.copyMakeBorder(a, 0, 0, pad, pad, cv2.BORDER_WRAP), (0, 0), sigma)[:, pad:-pad]


def join(steps, tones):
    """The map whose neighbours differ by `steps`, across and down, and which is `tones`
    where it is blurred: least squares, which cosines solve at once."""
    size = len(tones)
    out = np.empty_like(tones)
    turn = 2 - 2 * np.cos(np.pi * np.arange(size, dtype=np.float32) / size)
    keep = (TONE / size) ** 2
    for k in range(3):
        across, down = (step[..., k] for step in steps)
        gather = keep * tones[..., k]
        gather[:, :-1] -= across
        gather[:, 1:] += across
        gather[:-1] -= down
        gather[1:] += down
        out[..., k] = idctn(dctn(gather, norm="ortho", workers=4) / (turn[:, None] + turn + keep), norm="ortho", workers=4)
    return out


def fuse(samples, size, light=True, tone=True):
    """samples: a function that yields, per view, dictionaries with u, v, color (BGR 0 to
    255), normal in the room, turn (room to camera), sight (0 to 1, how squarely it was
    seen) and best (how much it should count for detail).

    Returns the map as logarithms, which of its texels were seen, and what the light was.
    """
    small = size // 8
    turns, cells, best, near = [], [], [], []
    for s in samples():
        most = np.zeros(small * small, np.float32)
        at = [np.clip((s[k] * small).astype(int), 0, small - 1) for k in "vu"]
        np.maximum.at(most, at[0] * small + at[1], s["best"].astype(np.float32))
        most = most.reshape(small, small)
        # A view hands over before it loses sight, or its last pixels would show as an edge.
        there = cv2.morphologyEx((most > 0).astype(np.uint8), cv2.MORPH_CLOSE, np.ones((3, 3), np.uint8))
        near.append(np.minimum(cv2.distanceTransform(there, cv2.DIST_L2, 5) / 5, 1))
        best.append(most * near[-1])
        texel = np.clip((s["v"] * COARSE).astype(int), 0, COARSE - 1) * COARSE + np.clip((s["u"] * COARSE).astype(int), 0, COARSE - 1)
        found, back, number = np.unique(texel, return_inverse=True, return_counts=True)
        weight = np.bincount(back, s["sight"] ** 2)
        mean = lambda a: np.stack([np.bincount(back, a[:, k] * s["sight"] ** 2) for k in range(3)], 1) / weight[:, None]
        normal = mean(s["normal"])
        keep = number > 3
        cells.append((found[keep], mean(logs(s["color"]))[keep], (normal / np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1e-6))[keep], weight[keep] / number[keep]))
        turns.append(s["turn"])
    count = COARSE * COARSE
    each = np.zeros((len(cells), 9, 3))
    shared = np.zeros((9, 3))
    before = after = 0.0
    if light:
        each = solve(cells, turns, count)
        total, color, normal = np.zeros(count), np.zeros((count, 3)), np.zeros((count, 3))
        for (texel, c, n, w), turn, fit in zip(cells, turns, each):
            np.add.at(total, texel, w)
            np.add.at(color, texel, (c - basis(n @ turn.T) @ fit) * w[:, None])
            np.add.at(normal, texel, n * w[:, None])
        seen = total > 0
        color, normal = color[seen] / total[seen, None], normal[seen]
        normal /= np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1e-6)
        shared = common(color, normal, total[seen])
        moved = basis(normal) @ shared
        before, after = (float(np.std(v.mean(1))) for v in (color, color - moved))
    detail = np.zeros((size, size, 4), np.float32)
    steps = [np.zeros((size, size - 1, 4), np.float32), np.zeros((size - 1, size, 4), np.float32)]
    sigma = small / TONE
    kept = []
    first = np.argmax(best, 0)
    for i, (s, turn, fit) in enumerate(zip(samples(), turns, each)):
        color = logs(s["color"]) - basis(s["normal"] @ turn.T) @ fit - basis(s["normal"]) @ shared
        ones = np.ones((len(color), 1))
        low = splat((s["u"], s["v"]), small, np.hstack([color, ones, (s["sight"] ** 2)[:, None]]))
        there = low[..., 3:4]
        # Fade a view out before it loses sight of the surface.
        inside = cv2.distanceTransform((there[..., 0] > 0.5).astype(np.uint8), cv2.DIST_L2, 5)
        fade = np.minimum(inside / (3 * sigma), 1) ** 2
        own = blur(low[..., :4], sigma)
        own = own[..., :3] / np.maximum(own[..., 3:], 1e-6)
        if tone:
            weight = (fade * low[..., 4] / np.maximum(there[..., 0], 1e-6) + 1e-5 * (inside > 0))[..., None]
            kept.append((own, weight))
        if tone:
            x, y = (s["u"] * small - 0.5).astype(np.float32), (s["v"] * small - 0.5).astype(np.float32)
            side = int(np.ceil(np.sqrt(len(x))))
            grid = lambda a: np.pad(a, (0, side * side - len(a))).reshape(side, side)
            mine = near[i] * blur(((first == i) & (best[i] > 0)).astype(np.float32), 2)
            share = cv2.remap(mine, grid(x), grid(y), cv2.INTER_LINEAR, borderMode=cv2.BORDER_REPLICATE).reshape(-1, 1)[: len(x)] + 1e-4
        else:
            share = s["best"][:, None] ** 4
        own = splat((s["u"], s["v"]), size, np.hstack([color * share, share]))
        detail += own
        if tone:
            own[..., :3] /= np.maximum(own[..., 3:], 1e-12)
            for step, (a, b) in zip(steps, ((own[:, :-1], own[:, 1:]), (own[:-1], own[1:]))):
                weight = np.minimum(a[..., 3:], b[..., 3:])
                step[..., :3] += (b[..., :3] - a[..., :3]) * weight
                step[..., 3:] += weight
    seen = detail[..., 3] > 0
    if tone:
        total = sum(w for _, w in kept)
        tones = sum(o * w for o, w in kept) / np.maximum(total, 1e-12)
        tones = blur(np.where(total > 0, tones, 0) * (total > 0), sigma / 2) / np.maximum(blur((total[..., 0] > 0).astype(np.float32), sigma / 2), 1e-3)[..., None]
        tones = cv2.resize(tones.astype(np.float32), (size, size), interpolation=cv2.INTER_LINEAR)
        out = join([step[..., :3] / np.maximum(step[..., 3:], 1e-12) for step in steps], tones)
        # The last a view shows of a surface that turns away is backdrop and glare. A gap
        # takes its colour from further in.
        rim = int(size * RIM)
        whole = cv2.morphologyEx(seen.astype(np.uint8), cv2.MORPH_CLOSE, np.ones((7, 7), np.uint8))
        seen &= cv2.erode(whole, np.ones((2 * rim + 1, 2 * rim + 1), np.uint8)) > 0
    else:
        out = detail[..., :3] / np.where(seen, detail[..., 3], 1)[..., None]
    # Accelerate raises floating-point flags in matmul for nothing, so look at the numbers.
    assert np.isfinite(each).all() and np.isfinite(shared).all() and np.isfinite(out).all()
    record = {
        "spread_of_tone_with_shared_light": round(before, 3),
        "spread_of_tone_without": round(after, 3),
        "shared_light_from_above_over_below": round(float(np.exp((basis(np.array([0, 1.0, 0])) - basis(np.array([0, -1.0, 0]))) @ shared.mean(1))), 3),
        "exposure_of_views": [round(float(np.exp(f[0].mean())), 3) for f in each],
    }
    return out, seen, record
