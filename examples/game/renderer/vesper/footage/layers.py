# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88", "scipy==1.15.3"]
# ///
"""Bake footage of a person onto the skin atlas, for grow.py to part.

    uv run vesper/footage/layers.py skin <out> <shoots> <footage>
    uv run vesper/footage/layers.py beard <out> <shoots> <footage> <view> ...

See ../README.md. fuse.py takes the light out and blends the views.
"""

import argparse
import json
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
sys.path.insert(1, str(Path(__file__).parent.parent))

import bake as baker
from fuse import fuse
from views import SKIN, Take, border, load


def nearest_skin(model):
    """The skin atlas, for whatever grows on it: the place of the closest skin."""
    from rig import triangles
    from scipy.spatial import cKDTree

    corners, uv = triangles(model, "^(Face|Body_(0|16|32|96|128|160|224))$")
    edges = corners[:, 1:] - corners[:, :1]
    area = np.linalg.norm(np.cross(edges[:, 0], edges[:, 1]), axis=1)
    good = area > 1e-10
    corners, uv, edges, area = corners[good], uv[good], edges[good], area[good]
    # How the atlas changes along each triangle. Off its plane it does not.
    slope = np.einsum("nij,njk->nik", np.linalg.pinv(edges.astype(np.float64)), uv[:, 1:] - uv[:, :1])
    random = np.random.default_rng(1)
    pick = random.choice(len(area), 900_000, p=area / area.sum())
    a, b = random.random((2, len(pick)))
    a, b = np.where(a + b > 1, 1 - a, a), np.where(a + b > 1, 1 - b, b)
    tree = cKDTree(corners[pick, 0] + a[:, None] * edges[pick, 0] + b[:, None] * edges[pick, 1])

    def chart(p):
        triangle = pick[tree.query(p, workers=4)[1]]
        at = uv[triangle, 0] + np.einsum("ni,nij->nj", p - corners[triangle, 0], slope[triangle])
        return at[:, 0], at[:, 1]

    return chart


def spread(u, v, size):
    """Texels a pixel covers. A view that has more pixels there shows finer detail."""
    uy, ux = np.gradient(u * size)
    vy, vx = np.gradient(v * size)
    return np.maximum(np.abs(ux * vy - uy * vx), 0.05)


def painted(shoots, footage, names, chart, size):
    """Samples of dressed views, whose place on the map follows from the depth pass."""
    loaded = {s: load(shoots / s) for s in {n.split("/")[0] for n in names}}

    def samples():
        for name in names:
            shoot, frame = name.split("/")
            view = loaded[shoot][frame]
            image = cv2.imread(str(footage / f"{name}.png"), cv2.IMREAD_UNCHANGED)
            take = Take(view, image)
            use = (take.usable > 0) & (view.material == SKIN) & (view.facing > 0.35)
            if use.sum() < 500:
                continue
            u, v = np.zeros((2, *use.shape))
            u[use], v[use] = chart(view.position[use].astype(np.float64))
            sight = (view.facing * border(view.size))[use]
            yield {
                "u": u[use],
                "v": v[use],
                "color": image[..., :3][use],
                "normal": view.normal[use],
                "turn": view.world[:3, :3],
                "sight": sight,
                "best": sight**4 / np.sqrt(spread(u, v, size)[use]),
            }

    return samples


def cloth(image, skin):
    """Where the actor's plain grey clothes reach further than the mesh's.

    Not for the upper 0.3 of the atlas's left half: a shaved scalp is as grey.
    """
    soft = cv2.GaussianBlur(image[..., :3], (0, 0), 3).astype(np.float32) + 1
    warm = np.log(soft[..., 2] / soft[..., 0])
    grey = warm < 0.5 * np.median(warm[skin])
    return cv2.dilate(grey.astype(np.uint8), np.ones((13, 13), np.uint8)) > 0


def filmed(shoots, footage, size):
    """Samples of the bare shoots of ../bake.py, which have the atlas in a pass."""

    def samples():
        for folder in sorted(p for p in footage.iterdir() if (p / "actor.json").exists()):
            views = load(shoots / folder.name)
            for path in sorted(folder.glob("Rest_*.png")):
                view = views[path.stem]
                image = cv2.imread(str(path), cv2.IMREAD_UNCHANGED)
                u, v, part, facing = baker.passes(view.shoot, view.name)
                square = np.ones((5, 5), np.uint8)
                use = cv2.erode((part == baker.SKIN).astype(np.uint8), square) > 0
                use &= (facing > baker.FACING) & (cv2.dilate(baker.backdrop(image, part).astype(np.uint8), square) == 0)
                if image.shape[2] == 4:
                    use &= image[..., 3] == 255
                use &= ~cloth(image, use) | ((u < 0.5) & (v > 0.7))
                if use.sum() < 500:
                    continue
                sight = (facing * border(view.size))[use]
                yield {
                    "u": u[use],
                    "v": v[use],
                    "color": image[..., :3][use],
                    "normal": view.normal[use],
                    "turn": view.world[:3, :3],
                    "sight": sight,
                    "best": sight**8 / spread(u, v, size)[use],
                }

    return samples


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("layer", choices=["skin", "beard"])
    parser.add_argument("out", type=Path)
    parser.add_argument("shoots", type=Path)
    parser.add_argument("footage", type=Path)
    parser.add_argument("views", nargs="*")
    parser.add_argument("--size", type=int, default=2048)
    parser.add_argument("--plain", action="store_true", help="neither take the light out nor blend, to compare")
    args = parser.parse_args()
    if args.layer == "skin":
        samples = filmed(args.shoots, args.footage, args.size)
    else:
        chart = nearest_skin(Path(__file__).parent.parent / "kael.glb")
        samples = painted(args.shoots, args.footage, args.views, chart, args.size)
    color, seen, record = fuse(samples, args.size, light=not args.plain, tone=not args.plain)
    args.out.mkdir(parents=True, exist_ok=True)
    known = baker.fill(color.astype(np.float32), seen.astype(np.float32))
    np.savez(args.out / f"{args.layer}.npz", color=known.astype(np.float16), seen=seen)
    record.update(size=args.size, seen=round(float(seen.mean()), 4))
    record["views"] = args.views or sorted(p.parent.name for p in args.footage.glob("*/actor.json"))
    # grow.py joins the records of skin and beard.
    (args.out / f"{args.layer}.json").write_text(json.dumps(record, indent="\t") + "\n")
    print(json.dumps(record))
