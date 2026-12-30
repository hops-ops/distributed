# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["mlx==0.32.5", "numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Fit Gaussians on the skinned mesh of an actor to its painted footage.

    uv run vesper/gaussian/fit.py <model.glb> <shoots> <footage> <out> [--count N] [--steps N] [--seed N] [--crisp X]

<shoots> and <footage> are what capture.mjs and paint.py wrote. Views that
actor.json marks as held out are never trained on: they are scored at the end.

Every Gaussian belongs to one point of one triangle. It is fitted in the rest
pose as an offset from that point, so the skin of the model moves it.
"""

import argparse
import json
import sys
import time
from pathlib import Path

import cv2
import mlx.core as mx
import numpy as np

sys.path.insert(0, str(Path(__file__).parent.parent))
sys.path.insert(0, str(Path(__file__).parent))
import splat
from bake import fill
from rig import Rig
from views import BEARD, GROUPS, HAIR, Take, bare, border, carry, gather, load

BACKDROP = 128 / 255
EYES, MOUTH, SHELL, TRIM, METAL, VEST, JEANS = 2, 3, 6, 7, 8, 9, 10
# Kael's hair is dark brown. Anything on it brighter than this is not hair.
FAIR = 0.36
# How far a Gaussian may leave the surface, in metres.
LOOSE = {HAIR: 0.010, BEARD: 0.006}
RATES = {"shift": 3e-5, "turn": 2e-3, "scale": 8e-3, "solid": 3e-2, "color": 6e-3}


def quaternion(frame):
    """Unit quaternions (w, x, y, z) of N rotation matrices."""
    m = frame
    trace = np.stack(
        [
            1 + m[:, 0, 0] + m[:, 1, 1] + m[:, 2, 2],
            1 + m[:, 0, 0] - m[:, 1, 1] - m[:, 2, 2],
            1 - m[:, 0, 0] + m[:, 1, 1] - m[:, 2, 2],
            1 - m[:, 0, 0] - m[:, 1, 1] + m[:, 2, 2],
        ],
        axis=1,
    )
    pick = trace.argmax(1)
    a, b, c = m[:, 2, 1] - m[:, 1, 2], m[:, 0, 2] - m[:, 2, 0], m[:, 1, 0] - m[:, 0, 1]
    d, e, f = m[:, 0, 1] + m[:, 1, 0], m[:, 0, 2] + m[:, 2, 0], m[:, 1, 2] + m[:, 2, 1]
    rows = np.stack(
        [
            np.stack([trace[:, 0], a, b, c], 1),
            np.stack([a, trace[:, 1], d, e], 1),
            np.stack([b, d, trace[:, 2], f], 1),
            np.stack([c, e, f, trace[:, 3]], 1),
        ]
    )
    q = rows[pick, np.arange(len(m))]
    return q / np.linalg.norm(q, axis=1, keepdims=True)


def frames(corners):
    """Right-handed frame per triangle: its longest edge, across it, and the normal."""
    edges = np.stack([corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 1], corners[:, 0] - corners[:, 2]], 1)
    longest = edges[np.arange(len(edges)), np.linalg.norm(edges, axis=2).argmax(1)]
    along = longest / np.maximum(np.linalg.norm(longest, axis=1, keepdims=True), 1e-12)
    normal = np.cross(edges[:, 0], edges[:, 1])
    area = np.linalg.norm(normal, axis=1)
    normal = np.where(area[:, None] > 1e-14, normal / np.maximum(area, 1e-14)[:, None], np.cross(along, [0.0, 0.31, 0.95]))
    normal /= np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1e-12)
    return np.stack([along, np.cross(normal, along), normal], axis=2), area / 2


def look(points, normal, takes, pitch=0.0):
    """gather for a plain list of points. Both sides of hair and cloth are painted."""
    wide = 1024
    pad = -len(points) % wide
    grid = lambda a: np.concatenate([a, np.repeat(a[-1:], pad, 0)]).reshape(-1, wide, 3).astype(np.float32)
    flat = lambda a: a.reshape(-1, *a.shape[2:])[: len(points)]
    front, back = (gather(grid(points), grid(n), takes, pitch) for n in (normal, -normal))
    pick = back[1] > front[1]
    return (
        flat(np.where(pick[..., None], back[0], front[0])),
        flat(np.maximum(front[1], back[1])),
        flat(np.minimum(front[2], back[2])),
    )


def sow(rig, takes, count, rng):
    """Place Gaussians over the surface, as dense as the closest view can tell apart."""
    corners = rig.position[rig.face]
    frame, area = frames(corners)
    middle = corners.mean(1)
    tries = 6
    seen, pixel = np.zeros(len(area), bool), np.full(len(area), np.inf)
    for _ in range(tries):
        at = rng.dirichlet([1, 1, 1], len(area))
        _, sight, fine = look((corners * at[..., None]).sum(1), frame[:, :, 2], takes)
        seen |= sight > 0
        pixel = np.minimum(pixel, fine)
    # Hidden cloth and skin still show when the body moves. Hidden eyes, teeth
    # and the back of the vest never do.
    keep = seen | np.isin(rig.part, [1, SHELL, TRIM, JEANS])
    keep &= middle[:, 1] > min(t.view.position[np.isfinite(t.view.z)][:, 1].min() for t in takes) - 0.02
    density = np.where(seen, 1 / np.minimum(pixel, 0.002) ** 2, 1 / 0.004**2) * keep
    share = area * density
    # Hair is dozens of ribbons deep, so by area it would take two thirds of
    # them and starve the jacket. Give each part what it fills of the footage.
    filled = sum(np.bincount(t.view.part[t.usable > 0], minlength=20) for t in takes)
    total = np.bincount(rig.part, share, minlength=20)
    share *= (filled / np.maximum(total, 1e-12))[rig.part]
    density = share / np.maximum(area, 1e-15)
    face = rng.choice(len(area), count, p=share / share.sum())
    at = rng.dirichlet([1, 1, 1], count)
    gap = np.sqrt(share.sum() / count / np.maximum(density[face], 1e-9))
    return face, at, gap, frame[face], seen[face]


def window():
    x = np.arange(11) - 5
    k = np.exp(-(x**2) / (2 * 1.5**2))
    return mx.array((k / k.sum()).astype(np.float32))


KERNEL = window()


def blur(image):
    c = image.shape[-1]
    row = mx.broadcast_to(KERNEL[None, None, :, None], (c, 1, 11, 1))
    column = mx.broadcast_to(KERNEL[None, :, None, None], (c, 11, 1, 1))
    return mx.conv2d(mx.conv2d(image[None], row, groups=c), column, groups=c)[0]


def ssim(a, b):
    """Structural similarity per pixel, 5 pixels smaller on each side. Values 0 to 1."""
    ma, mb = blur(a), blur(b)
    va, vb, ab = blur(a * a) - ma * ma, blur(b * b) - mb * mb, blur(a * b) - ma * mb
    return (((2 * ma * mb + 1e-4) * (2 * ab + 9e-4)) / ((ma * ma + mb * mb + 1e-4) * (va + vb + 9e-4))).mean(-1)


def matte(view, image):
    """How opaque the actor is at each pixel, and how far to trust the pixel."""
    body = view.part > 0
    lum = image[..., :3].astype(np.float32).mean(2) / 255
    loose = int(0.005 * view.focal / np.median(view.z[np.isfinite(view.z)]))
    hair = cv2.dilate((view.part == HAIR).astype(np.uint8), np.ones((2 * loose + 1, 2 * loose + 1), np.uint8)) > 0
    # Dark hair over a mid-grey backdrop: its darkness is its coverage.
    dark = np.clip((BACKDROP - 0.03 - lum) / (BACKDROP - 0.03 - 0.2), 0, 1)
    solid = np.where(body & ~bare(view, image), 1.0, np.where(hair & ~body, dark, 0.0)).astype(np.float32)
    trust = np.where(image[..., 3] == 255, 1.0, 0.5) * border(view.size, 48)
    trust = np.where(view.pointed, 0, trust)
    return solid, trust.astype(np.float32)


def around(solid, margin=32):
    """The box of whole tiles around the actor, so empty backdrop costs nothing."""
    ends = []
    for axis in (0, 1):
        used = np.flatnonzero((solid > 0).any(axis))
        low = max(used[0] - margin, 0) // splat.TILE * splat.TILE
        high = min(-(-(used[-1] + margin) // splat.TILE) * splat.TILE, solid.shape[1 - axis])
        ends.append((int(low), int(high - low)))
    (x, width), (y, height) = ends
    return x, y, width, height


class Fit:
    def __init__(self, rig, takes, count, seed=0, crisp=4.0):
        self.crisp = crisp
        self.rng = np.random.default_rng(seed)
        self.rig = rig
        self.face, self.at, gap, frame, self.seen = sow(rig, takes, count, self.rng)
        self.part = rig.part[self.face]
        corners = rig.position[rig.face[self.face]]
        self.anchor = mx.array((corners * self.at[..., None]).sum(1).astype(np.float32))
        color, sight, _ = look(np.array(self.anchor), frame[:, :, 2], takes)
        # What no view saw takes the colour of the nearest seen Gaussian of its part.
        for part in np.unique(self.part):
            here, blind = (np.flatnonzero((self.part == part) & s) for s in (sight > 0, sight <= 0))
            if len(here) and len(blind):
                points = np.array(self.anchor)
                some = here[self.rng.permutation(len(here))[:4000]]
                for chunk in np.array_split(blind, len(blind) // 2000 + 1):
                    away = ((points[chunk][:, None] - points[some][None]) ** 2).sum(2)
                    color[chunk] = color[some[away.argmin(1)]]
        # Where the actor's hairline sits higher than the model's, the footage
        # shows skin over hair ribbons. Start those out transparent.
        bright = (self.part == HAIR) & (color.mean(1) / 255 > FAIR)
        stretch = np.where(np.isin(self.part, [HAIR, BEARD]), 2.0, 1.0)
        size = np.stack([0.6 * gap * stretch, 0.6 * gap / stretch, 0.15 * gap], 1)
        self.loose = mx.array(np.array([LOOSE.get(p, 0.003) for p in range(20)], np.float32)[self.part])
        self.widest = mx.array(np.log(np.maximum(6 * gap, 1e-4)).astype(np.float32))
        self.values = {
            "shift": mx.zeros((count, 3)),
            "turn": mx.array(quaternion(frame).astype(np.float32)),
            "scale": mx.array(np.log(size).astype(np.float32)),
            "solid": mx.array(np.where(bright, -3.0, 2.0).astype(np.float32)),
            "color": mx.array((color[:, ::-1] / 255).astype(np.float32)),
        }
        self.dark = mx.array((self.part == HAIR).astype(np.float32))
        self.first = {k: mx.zeros_like(v) for k, v in self.values.items()}
        self.second = {k: mx.zeros_like(v) for k, v in self.values.items()}
        self.pull = mx.zeros((count,))

    def draw(self, values, view, box=None):
        """box: x, y, width and height of the part to draw, in pixels."""
        x, y, width, height = box or (0, 0, *view.size)
        world = mx.array(view.world.astype(np.float32))
        axes = splat.basis(values["turn"]) * mx.exp(values["scale"])[:, None]
        return splat.render(
            self.anchor + values["shift"], axes, mx.sigmoid(values["solid"]), values["color"], world,
            view.focal, (width, height), (view.size[0] / 2 - x, view.size[1] / 2 - y),
        )  # fmt: skip

    def strands(self, view):
        """Only the hair and beard, with the rest of the actor still in front of
        them where it is: premultiplied colour and coverage."""
        mine = mx.array(np.isin(self.part, [HAIR, BEARD]).astype(np.float32))[:, None]
        tint = np.array(self.draw({**self.values, "color": self.values["color"] * mine}, view))[..., :3]
        return tint, np.array(self.draw({**self.values, "color": mx.repeat(mine, 3, axis=1)}, view))[..., :1]

    def loss(self, values, crisp, view, box, target, solid, trust, ground):
        drawn = self.draw(values, view, box)
        image = drawn[..., :3] + (1 - drawn[..., 3:]) * ground
        # The footage was shot on grey. Put it on the same ground as the drawing.
        wanted = target + (1 - solid[..., None]) * (ground - BACKDROP)
        weight = trust / mx.maximum(trust.mean(), 1e-3)
        off = (mx.abs(image - wanted).mean(-1) * weight).mean()
        shape = ((1 - ssim(image, wanted)) * weight[5:-5, 5:-5]).mean()
        cover = (mx.abs(drawn[..., 3] - solid) * weight).mean()
        away = mx.linalg.norm(values["shift"] + 1e-9, axis=1)
        stray = mx.maximum(away - self.loose, 0).mean() * 200
        wide = mx.maximum(values["scale"] - self.widest[:, None], 0).mean()
        # Hair is dark. A bright ribbon is skin seen past it, so let it fade.
        fair = (mx.maximum(values["color"].mean(1) - FAIR, 0) * mx.sigmoid(values["solid"]) * self.dark).mean() * 5
        # Half-transparent Gaussians hang about the outline as haze and cost
        # overdraw for nothing. Late in the fit, make each one be there or not.
        there = mx.sigmoid(values["solid"])
        haze = (there * (1 - there)).mean() * crisp
        return 0.8 * off + 0.2 * shape + 0.2 * cover + stray + fair + haze + 0.1 * wide

    def step(self, count, total, *scene):
        crisp = self.crisp * max(0, 2 * count / total - 1)
        value, grads = mx.value_and_grad(self.loss)(self.values, crisp, *scene)
        cool = 0.02 ** (count / total)
        for key, grad in grads.items():
            rate = RATES[key] * (cool if key == "shift" else max(cool, 0.1))
            self.first[key] = 0.9 * self.first[key] + 0.1 * grad
            self.second[key] = 0.999 * self.second[key] + 0.001 * grad * grad
            m, v = self.first[key] / (1 - 0.9 ** (count + 1)), self.second[key] / (1 - 0.999 ** (count + 1))
            self.values[key] = self.values[key] - rate * m / (mx.sqrt(v) + 1e-15)
        self.pull = self.pull + mx.linalg.norm(grads["shift"], axis=1)
        mx.eval(value, self.values, self.first, self.second, self.pull)
        return value.item()

    def respawn(self):
        """Move Gaussians that have faded onto the ones the footage pulls at hardest."""
        solid = np.array(self.values["solid"])
        dead = np.flatnonzero(solid < -3.5)
        pull = np.array(self.pull)
        pull[dead] = 0
        self.pull = mx.zeros_like(self.pull)
        if not len(dead) or pull.sum() <= 0:
            return 0
        chance = pull / pull.sum()
        parent = self.rng.choice(len(pull), min(len(dead), np.count_nonzero(chance)), p=chance, replace=False)
        dead = dead[: len(parent)]
        state = {k: np.array(v) for k, v in self.values.items()}
        size = np.exp(state["scale"][parent])
        axes = np.array(splat.basis(mx.array(state["turn"][parent])))
        step = np.einsum("nij,nj->ni", axes, size * self.rng.normal(size=size.shape) * 0.7)
        anchor = np.array(self.anchor)
        for v in state.values():
            v[dead] = v[parent]
        state["shift"][dead] += step
        for who in (dead, parent):
            state["scale"][who] = np.log(size * 0.8)
        anchor[dead] = anchor[parent]
        limits = [np.array(a) for a in (self.loose, self.widest, self.dark)]
        for column in (self.face, self.at, self.part, self.seen, *limits):
            column[dead] = column[parent]
        self.anchor = mx.array(anchor)
        self.loose, self.widest, self.dark = (mx.array(a) for a in limits)
        self.values = {k: mx.array(v) for k, v in state.items()}
        for store in (self.first, self.second):
            for k, v in store.items():
                v = np.array(v)
                v[dead] = v[parent] = 0
                store[k] = mx.array(v)
        return len(dead)

    def save(self, path):
        values = {k: np.array(v) for k, v in self.values.items()}
        np.savez(path, face=self.face, at=self.at.astype(np.float32), part=self.part, anchor=np.array(self.anchor), **values)


def score(image, truth, mask):
    """PSNR over the mask, and SSIM averaged over it. Images are 0 to 1."""
    if mask.sum() == 0:
        return {}
    a, b = mx.array(image.astype(np.float32)), mx.array(truth.astype(np.float32))
    error = float(((image - truth) ** 2)[mask].mean())
    return {
        "psnr": round(-10 * np.log10(error), 2),
        "ssim": round(float(np.array(ssim(a, b))[mask[5:-5, 5:-5]].mean()), 4),
        "share": round(float(mask.mean()), 4),
    }


def report(view, image, truth, solid):
    """Scores over the actor, over what this view painted itself, and over its parts."""
    body = solid > 0.5
    fresh = truth[..., 3] == 255
    wanted = truth[..., 2::-1].astype(np.float32) / 255
    masks = {
        "actor": body,
        "actor, painted here": body & fresh,
        "actor, carried here": body & ~fresh,
        "skin": body & (view.part == 1),
        "hair": body & np.isin(view.part, [HAIR]),
        "jacket": body & np.isin(view.part, [SHELL, TRIM, METAL]),
        "jeans": body & (view.part == JEANS),
    }
    return {k: score(image, wanted, m) for k, m in masks.items() if m.mean() > 1e-3}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("model", type=Path)
    parser.add_argument("shoots", type=Path)
    parser.add_argument("footage", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--count", type=int, default=250_000)
    parser.add_argument("--steps", type=int, default=6000)
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--crisp", type=float, default=4.0, help="how hard half-transparent Gaussians are pushed out")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    mx.set_cache_limit(4 << 30)

    actor = json.loads((args.footage / "actor.json").read_text())
    shoots, train, hold = {}, [], []
    for entry in actor["views"]:
        shoot, name = entry["view"].split("/")
        shoots.setdefault(shoot, None)
        shoots[shoot] = shoots[shoot] or load(args.shoots / shoot)
        image = cv2.imread(str(args.footage / shoot / f"{name}.png"), cv2.IMREAD_UNCHANGED)
        (hold if entry["held_out"] else train).append(Take(shoots[shoot][name], image))
    parts = json.loads((args.shoots / next(iter(shoots)) / "shoot.json").read_text())["parts"]
    rig = Rig(args.model, parts)
    print(f"{len(train)} views to fit, {len(hold)} held out", flush=True)

    fit = Fit(rig, train, args.count, args.seed, args.crisp)
    scenes = []
    for take in train:
        view, image = take.view, take.image
        solid, trust = matte(view, image)
        rgb = image[..., 2::-1].astype(np.float32) / 255
        rgb = np.where((solid > 0)[..., None], rgb, BACKDROP)
        x, y, width, height = box = around(solid)
        cut = (slice(y, y + height), slice(x, x + width))
        scenes.append((view, box, *(mx.array(a[cut].astype(np.float32)) for a in (rgb, solid, trust))))
    rng = np.random.default_rng(args.seed)
    start, queue, recent, log = time.time(), [], [], []
    for count in range(args.steps):
        queue = queue or list(rng.permutation(len(scenes)))
        ground = mx.array(rng.uniform(0, 1, 3).astype(np.float32))
        recent.append(fit.step(count, args.steps, *scenes[queue.pop()], ground))
        if count % 200 == 199:
            moved = fit.respawn() if count < 0.8 * args.steps else 0
            line = {"step": count + 1, "loss": round(float(np.mean(recent)), 5), "moved": moved, "seconds": round(time.time() - start)}
            log.append(line)
            print(line, flush=True)
            recent = []
        if count % 1000 == 999:
            fit.save(args.out / "actor.npz")
    fit.save(args.out / "actor.npz")
    seconds = round(time.time() - start)

    result = {"count": args.count, "steps": args.steps, "crisp": args.crisp, "seconds": seconds, "log": log, "views": {}}
    for kind, takes in (("fitted", train), ("held out", hold)):
        for take in takes:
            view, image = take.view, take.image
            drawn = np.array(fit.draw(fit.values, view))
            flat = np.clip(drawn[..., :3] + (1 - drawn[..., 3:]) * BACKDROP, 0, 1)
            solid, _ = matte(view, image)
            scores = {"kind": kind, "gaussians": report(view, flat, image, solid)}
            if kind == "held out":
                # The same footage as a texture on the mesh: the best view of every
                # point, with no Gaussians and no fitting.
                color, sight = carry(view, train)
                mesh = np.full_like(color, 128)
                for group in GROUPS:
                    here = np.isin(view.part, group)
                    known = (here & (sight > 0)).astype(np.float32)
                    mesh[here] = (fill(color, known) if known.any() else color)[here]
                mesh = mesh[..., ::-1] / 255
                scores["texture"] = report(view, mesh, image, solid)
                scores["texture sees"] = round(float((sight > 0)[solid > 0.5].mean()), 4)
                # The hybrid: that texture, with the hair and beard alone as Gaussians.
                tint, cover = fit.strands(view)
                both = np.clip(tint + (1 - cover) * mesh, 0, 1)
                scores["hybrid"] = report(view, both, image, solid)
                for name, picture in (("texture", mesh), ("hybrid", both)):
                    cv2.imwrite(str(args.out / f"{view.shoot.name}_{view.name}.{name}.png"), (picture[..., ::-1] * 255).round().astype(np.uint8))
            cv2.imwrite(str(args.out / f"{view.shoot.name}_{view.name}.png"), (flat[..., ::-1] * 255).round().astype(np.uint8))
            result["views"][view.key] = scores
            print(view.key, kind, {k: v["actor"] for k, v in scores.items() if isinstance(v, dict)}, flush=True)
    (args.out / "fit.json").write_text(json.dumps(result, indent="\t") + "\n")
