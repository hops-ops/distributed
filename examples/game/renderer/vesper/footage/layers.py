# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88", "scipy==1.15.3"]
# ///
"""Bake footage of a person into the layers a player chooses between.

    uv run vesper/footage/layers.py skin <out> <shoots> <footage>
    uv run vesper/footage/layers.py beard|hair|tee|jeans <out> <shoots> <footage> <view> ...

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
from fuse import blur, fuse, srgb
from views import HAIR, JEANS, SKIN, TEE, Take, border, load

# Bare surface lands on linear 0.5, as in ../bake.py.
NEUTRAL = np.log(0.5)


def turned(radius, axis):
    """The angle of radius around axis, 0 to 1. It jumps where radius points back at the middle."""
    outward = np.cross([0.0, 0.0, 1.0], axis)
    outward /= np.linalg.norm(outward)
    return np.arctan2(radius @ np.cross(axis, outward), radius @ outward) / (2 * np.pi) + 0.5


# The charts below take rest positions in metres, n x 3. Each is a twin of the one in
# ../../src/render/avatar/cloth.wgsl.
def fabric(p):
    q = p * [1, 1, 1]
    q[:, 0] = np.abs(q[:, 0])
    shoulder, elbow, wrist = np.array([0.19, 1.47, -0.015]), np.array([0.387, 1.272, -0.03]), np.array([0.579, 1.092, 0.035])
    fore = (q - elbow) @ (wrist - elbow) > 0
    u = np.arctan2(p[:, 0], 0.02 - p[:, 2]) / (2 * np.pi) + 0.5
    v = 0.55 * np.clip((p[:, 1] - 0.95) / 0.75, 0, 1)
    for here, start, end, before in ((~fore, shoulder, elbow, 0.0), (fore, elbow, wrist, np.linalg.norm(elbow - shoulder))):
        axis = (end - start) / np.linalg.norm(end - start)
        along = (q - start) @ axis
        radius = q - start - along[:, None] * axis
        sleeve = here & (np.linalg.norm(radius, axis=1) <= 0.095) & (along + before >= -0.14)
        u = np.where(sleeve, np.where(p[:, 0] < 0, 0.5, 0) + 0.5 * turned(radius, axis), u)
        v = np.where(sleeve, 0.55 + 0.45 * np.clip((along + before + 0.14) / 0.72, 0, 1), v)
    return u, v


def legs(p):
    """Each leg unrolls about the line from hip to knee to ankle and opens at the inseam."""
    y = p[:, 1]
    x = np.abs(p[:, 0]) - np.interp(y, [0.084, 0.5, 0.939], [0.185, 0.145, 0.103])
    z = p[:, 2] - np.interp(y, [0.084, 0.5, 0.939], [-0.054, -0.01, 0.024])
    turn = np.arctan2(z, x) / (2 * np.pi) + 0.5
    return np.where(p[:, 0] < 0, 0.5, 0) + 0.5 * turn, np.clip((y - 0.06) / 1.02, 0, 1)


def crown(p):
    """The direction from the middle of the head: around it, and down from the top."""
    d = p - [0, 1.72, 0.03]
    return np.arctan2(d[:, 0], d[:, 2]) / (2 * np.pi) + 0.5, np.arccos(d[:, 1] / np.linalg.norm(d, axis=1)) / (0.75 * np.pi)


def nearest_skin(model):
    """The skin atlas, for whatever grows on it: the place of the closest skin."""
    from rig import triangles
    from scipy.spatial import cKDTree

    corners, uv = triangles(model, "^(Face|Body_(0|16|32|96))$")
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


def painted(shoots, footage, names, chart, kinds, size):
    """Samples of dressed views, whose place on the map follows from the depth pass."""
    loaded = {s: load(shoots / s) for s in {n.split("/")[0] for n in names}}

    def samples():
        for name in names:
            shoot, frame = name.split("/")
            view = loaded[shoot][frame]
            image = cv2.imread(str(footage / f"{name}.png"), cv2.IMREAD_UNCHANGED)
            take = Take(view, image)
            use = (take.usable > 0) & np.isin(view.material, kinds) & (view.facing > 0.35)
            # The painter's hairline and hems are not quite the mesh's. Lit this flat, dark hair is
            # never as bright as skin, nor as skin that shows between hairs, and blue denim is
            # never as red as a white shirt.
            stray = {HAIR: (image[..., :3].max(2), 85), JEANS: (image[..., 2], 150)}.get(kinds[0])
            if stray:
                bright = (cv2.GaussianBlur(stray[0], (0, 0), 3) > stray[1]).astype(np.uint8)
                use &= cv2.dilate(bright, np.ones((11, 11), np.uint8)) == 0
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


def folded(light, depth, kept, wide, even):
    """Part the lightness of a cloth into its colour and the slope of its folds.

    Lit from everywhere, a fold is dark for being deep. The light of the game finds it by
    its slope, and the colour keeps a share of it, for what no light gets into.

    depth: metres between folds e times as light as each other. kept: that share. wide: how
    wide a fold gets, in millimetres. even: dyed as one, so what is wider is no colour.
    """
    texels = args.size / 1024  # per millimetre
    folds, broad = blur(light, 3.5 * texels), blur(light, wide * texels)
    height = depth * (folds - broad)
    # Metres of height along the whole map, where linear 0 to 1 stands for -1 to 1.
    slopes = [np.gradient(height, axis=axis) * args.size for axis in (1, 0)]
    colour = light - (1 - kept) * (folds - broad)
    if even:
        colour += NEUTRAL - broad
    else:
        # Wear makes cloth paler. What is this dark and this wide stood in the shade.
        colour += np.maximum(NEUTRAL - 0.35 - broad, 0)
    return colour, [np.log(np.clip(0.5 + 0.5 * slope, 0.001, 1)) for slope in slopes]


def waist(color, seen):
    """What a shirt covers of the jeans goes on as it comes out below the hem, ever plainer."""
    size = len(seen)
    near = cv2.morphologyEx(seen.astype(np.uint8), cv2.MORPH_CLOSE, np.ones((9, 9), np.uint8))
    top = (size - 1 - np.argmax(near[::-1], 0)).astype(np.float32)[None]
    # Not from the hem's shadow, and not from a column with a gap.
    top = blur(cv2.erode(top, np.ones((1, size // 24))), size / 80) - size / 36
    y, x = np.mgrid[:size, :size].astype(np.float32)
    mirrored = cv2.remap(color, x, np.where(y > top, 2 * top - y, y), cv2.INTER_LINEAR)
    # Whiskers that meet their mirror image would close to rings.
    plain = np.clip((y - top) / (size / 100), 0, 1)[..., None]
    return mirrored + plain * (blur(mirrored, size / 50) - mirrored)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("layer", choices=["skin", "beard", "hair", "tee", "jeans"])
    parser.add_argument("out", type=Path)
    parser.add_argument("shoots", type=Path)
    parser.add_argument("footage", type=Path)
    parser.add_argument("views", nargs="*")
    parser.add_argument("--size", type=int, default=2048)
    parser.add_argument("--plain", action="store_true", help="neither take the light out nor blend, to compare")
    args = parser.parse_args()
    model = Path(__file__).parent.parent / "kael.glb"
    if args.layer == "skin":
        samples = filmed(args.shoots, args.footage, args.size)
    else:
        chart, kind = {
            "beard": lambda: (nearest_skin(model), SKIN),
            "hair": lambda: (crown, HAIR),
            "tee": lambda: (fabric, TEE),
            "jeans": lambda: (legs, JEANS),
        }[args.layer]()
        samples = painted(args.shoots, args.footage, args.views, chart, [kind], args.size)
    color, seen, record = fuse(samples, args.size, light=not args.plain, tone=not args.plain)
    args.out.mkdir(parents=True, exist_ok=True)
    known = baker.fill(color.astype(np.float32), seen.astype(np.float32))
    if args.layer == "jeans":
        known = waist(known, seen)
    np.savez(args.out / f"{args.layer}.npz", color=known.astype(np.float16), seen=seen)
    tone = np.percentile(color[seen], 75 if args.layer == "skin" else 50, axis=0)
    picture = srgb(known - tone + NEUTRAL).astype(np.uint8)
    cv2.imwrite(str(args.out / f"{args.layer}.png"), picture)
    if args.layer in ("hair", "tee", "jeans"):
        # A dye colours these, so only light and dark are kept.
        light = 2.2 * np.log(np.maximum(cv2.cvtColor(picture, cv2.COLOR_BGR2GRAY), 1) / 255).astype(np.float32)
        if args.layer == "hair":
            # Blue is where a camera saw hair. Elsewhere the drawn strands stay.
            near = cv2.morphologyEx(seen.astype(np.uint8), cv2.MORPH_CLOSE, np.ones((9, 9), np.uint8))
            sure = cv2.GaussianBlur(cv2.erode(near, np.ones((21, 21), np.uint8)).astype(np.float32), (0, 0), 7)
            red, others = light, [np.log(np.maximum(sure, 1e-4))] * 2
        else:
            # Jeans fade where they are worn, which is colour and no depth.
            red, others = folded(light, 0.02, 0.3, 17, True) if args.layer == "tee" else folded(light, 0.006, 0.8, 30, False)
        planes = [srgb(plane).astype(np.uint8) for plane in (*others[::-1], red)]
        quality = [cv2.IMWRITE_JPEG_QUALITY, 88, cv2.IMWRITE_JPEG_SAMPLING_FACTOR, cv2.IMWRITE_JPEG_SAMPLING_FACTOR_444]
        cv2.imwrite(str(args.out / "albedo.jpg"), cv2.merge(planes), quality)
    record.update(size=args.size, seen=round(float(seen.mean()), 4))
    record["views"] = args.views or sorted(p.parent.name for p in args.footage.glob("*/actor.json"))
    # grow.py joins the records of skin and beard.
    name = f"{args.layer}.json" if args.layer in ("skin", "beard") else "bake.json"
    (args.out / name).write_text(json.dumps(record, indent="\t") + "\n")
    print(json.dumps(record))
