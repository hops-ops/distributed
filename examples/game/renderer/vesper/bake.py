# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Project footage of capture shoots onto the GNM skin atlas.

    uv run vesper/bake.py <out> <shoot>=<footage> [<shoot>=<footage> ...] [--size N] [--bare P] [--grey]
    uv run vesper/bake.py <out> <shoot>=<footage> [<shoot>=<footage> ...] [--size N] --wear
    uv run vesper/bake.py --check <shoot>

<shoot> is a directory written by capture.mjs. <footage> holds one image
per frame, named like the frame; transparent pixels are left out. Each skin
pixel already knows its atlas coordinate, so no camera or mesh is read
here. The result is a skin set: albedo.jpg with the actor's own tone
divided out, and bake.json, which says per frame how the person fills the
mesh's outline. --check films a known pattern through one shoot and reports
how well the atlas recovers it.
"""

import json
import sys
from pathlib import Path

import cv2
import numpy as np

SKIN = 1
# Grazing surfaces stretch a pixel over many texels and sit on the outline,
# where footage is least likely to match the mesh and where stubble seen
# edge-on is a dark rim. Past 60 degrees a neighbouring view sees it better.
FACING = 0.5
# The actor's bare skin lands here: linear 0.5. The game doubles the
# atlas and multiplies it by the chosen tone, so brighter skin has headroom.
NEUTRAL = 188
# Stubble, hair, lips and creases are all darker than bare skin and nothing
# is brighter, so bare skin is this percentile of the atlas, not its median.
# The median of a shaved head is stubble, and dividing by it clips the face.
BARE = 75
# The blur of a bake with --wear, as a share of the atlas: 2.5 mm of jacket.
BLUR = 512
# Good pixels a texel needs before footage outweighs plain dye.
UNSEEN = 0.01


def passes(shoot: Path, name: str):
    atlas = cv2.imread(str(shoot / f"{name}.atlas.png"), cv2.IMREAD_UNCHANGED)
    assert atlas is not None and atlas.dtype == np.uint16, name
    v, u, part, facing = atlas[..., 1], atlas[..., 2], atlas[..., 0], atlas[..., 3]
    return u / 65535.0, v / 65535.0, part, facing / 65535.0


def backdrop(image, part):
    """Pixels that show the backdrop: its colour, in one piece with the mesh's surroundings."""
    # The top rows are backdrop in every shoot. The bottom ones may be shoulders.
    key = np.median(image[:8, :, :3].reshape(-1, 3), 0)
    like = (np.abs(image[..., :3].astype(np.int16) - key).max(axis=2) < 10).astype(np.uint8)
    labels = cv2.connectedComponents(like, connectivity=4)[1]
    return (like > 0) & np.isin(labels, np.unique(labels[(part == 0) & (like > 0)]))


def outline_error(empty, part):
    """How the person in the footage fills the mesh's outline, as shares. empty: its backdrop pixels.

    bare: mesh pixels that show the backdrop, the person is smaller.
    spill: pixels up to 24 px outside the mesh that are not backdrop.
    """
    mesh = part > 0
    near = cv2.dilate(mesh.astype(np.uint8), np.ones((49, 49), np.uint8)) > 0
    return {
        "bare": round(float(empty[mesh].mean()), 4),
        "spill": round(float((~empty)[near & ~mesh].mean()), 4),
    }


def fill(color, known):
    """Push-pull: texels nothing saw take the average of their surroundings.

    color holds a value wherever known is above zero. known is 0 to 1.
    """
    h, w = known.shape
    if min(h, w) <= 1:
        return color
    half = lambda a: cv2.resize(a, (w // 2, h // 2), interpolation=cv2.INTER_AREA) * 4
    total = half(known)
    mean = half(color * known[..., None]) / np.maximum(total, 1e-8)[..., None]
    coarse = cv2.resize(fill(mean, np.minimum(total, 1)), (w, h), interpolation=cv2.INTER_LINEAR)
    return known[..., None] * color + (1 - known[..., None]) * coarse


def wear(image, cloth):
    """How worn the denim is, as colour about its dye, and how far to trust each pixel.

    A fold turns blue cloth darker or lighter and leaves it as blue. Rubbing
    lets white cotton through, which makes it less blue. So wear is read from
    the balance of blue and red alone, and the light in the footage from none.
    """
    light = np.maximum(image / 255.0, 0.06) ** 2.2
    blue = np.log(light[..., 0] / light[..., 2])
    pale = np.where(cloth, np.median(blue[cloth]) - blue, 0)
    # The shader sews the seams and rubs them. This median is wider than they
    # are, 50 mm of cloth, and leaves the fade that runs on across them.
    pale = cv2.medianBlur(np.clip(pale * 80 + 128, 0, 255).astype(np.uint8), 45)
    # Rubbing never leaves cloth bluer than its dye. What looks so is shade.
    pale = np.clip((pale.astype(np.float32) - 128) / 80, 0, 0.35)
    # White mixed into indigo lifts red most, as red is what indigo takes away.
    color = np.exp(pale[..., None] * np.array([0.6, 1.1, 1.9]))
    # Shade has too little red left to measure.
    grey = light.mean(axis=2)
    return NEUTRAL * color ** (1 / 2.2), np.minimum(grey / np.median(grey[cloth]), 1) ** 2


def bake(takes, size: int, worn=False):
    """takes: (shoot, footage) pairs. footage(name, u, v) returns BGR or None."""
    color = np.zeros((size, size, 3), np.float64)
    weight = np.zeros((size, size), np.float64)
    frames = []
    for shoot, footage in takes:
        record = json.loads((shoot / "shoot.json").read_text())
        for frame in record["frames"]:
            u, v, part, facing = passes(shoot, frame["name"])
            image = footage(frame["name"], u, v)
            if image is None:
                continue
            h, w = part.shape
            if image.shape[:2] != part.shape:
                image = cv2.resize(image, (w, h), interpolation=cv2.INTER_CUBIC)
            # Stay two pixels inside every part: outlines never match exactly.
            inner = cv2.erode((part == SKIN).astype(np.uint8), np.ones((5, 5), np.uint8)) > 0
            # Where the person is slimmer than the mesh, the backdrop is not skin.
            empty = backdrop(image, part)
            use = inner & (facing > FACING) & (cv2.dilate(empty.astype(np.uint8), np.ones((5, 5), np.uint8)) == 0)
            if image.shape[2] == 4:
                use &= image[..., 3] == 255
                image = image[..., :3]
            if worn:
                image, trust = wear(image, use)
            # A view counts for more where it faces the skin squarely, where
            # one pixel covers few texels, and away from the frame's edge.
            uy, ux = np.gradient(u * size)
            vy, vx = np.gradient(v * size)
            spread = np.maximum(np.abs(ux * vy - uy * vx), 0.05)
            rows, cols = np.mgrid[:h, :w]
            edge = np.clip(np.minimum(np.minimum(rows, h - 1 - rows), np.minimum(cols, w - 1 - cols)) / 96, 0.02, 1)
            if worn:
                # Cloth has no pores to blur, so views blend, and each fades out
                # before it loses sight of the cloth at a fold or an outline.
                inside = cv2.distanceTransform(use.astype(np.uint8), cv2.DIST_L2, 5)
                square = (facing - FACING) / (1 - FACING) * np.minimum(inside / 24, 1)
                share = (np.maximum(square, 0) ** 2 * edge * trust)[use]
            else:
                # The fourth power lets the best view of a texel win almost alone:
                # averaging views that differ by a pixel would blur pores and hair.
                share = ((facing**8 * edge / spread)[use]) ** 4
            # Each pixel lands on the four texels around its coordinate. Where
            # footage is coarser than the atlas, nearest texels would leave
            # holes for the fill to smear over.
            x, y = u[use] * size - 0.5, v[use] * size - 0.5
            left, top = np.floor(x).astype(np.intp), np.floor(y).astype(np.intp)
            for dx, dy in ((0, 0), (1, 0), (0, 1), (1, 1)):
                part_share = share * np.abs(1 - dx - (x - left)) * np.abs(1 - dy - (y - top))
                at = (np.clip(top + dy, 0, size - 1), np.clip(left + dx, 0, size - 1))
                np.add.at(color, at, image[use] * part_share[:, None])
                np.add.at(weight, at, part_share)
            frames.append(
                {
                    "shoot": record["shoot"],
                    "name": frame["name"],
                    "pixels": int(use.sum()),
                    **outline_error(empty, part),
                }
            )
    seen = weight > 0
    if worn:
        # One pixel of footage covers several texels. Average over as much, so
        # that no pixel shows as a block. The shader weaves what is finer.
        blur = lambda a: cv2.GaussianBlur(a, (0, 0), size / BLUR)
        color, weight = blur(color), blur(weight)[..., None]
        # Cloth that no view saw well is plain dyed cloth.
        atlas = (color + UNSEEN * NEUTRAL) / (weight + UNSEEN)
    else:
        # Views compete with each other. Any texel a view saw outranks its neighbours.
        mean = (color / np.where(seen, weight, 1)[..., None]).astype(np.float32)
        atlas = np.clip(fill(mean, seen.astype(np.float32)), 0, 255)
    report = {
        "size": size,
        "frames": frames,
        "texels_seen": int(seen.sum()),
        "atlas_share_seen": round(float(seen.mean()), 4),
    }
    return atlas, seen, report


def neutral(atlas, seen, bare=BARE):
    """The atlas with the actor's bare skin tone divided out, and that tone as RGB.

    The game shades with this one map. It reads relief and roughness off it
    while drawing, since flat-lit footage measures neither.
    """
    tone = np.percentile(atlas[seen], bare, axis=0)
    return np.clip(atlas * (NEUTRAL / tone), 0, 255).astype(np.uint8), [round(float(c), 1) for c in tone[::-1]]


def pattern(u, v):
    """Smooth colour with fine stripes: errors show as blur or as shifts."""
    stripes = 0.5 + 0.5 * np.sin(u * 900) * np.sin(v * 900)
    return np.dstack([u * 255, v * 255, stripes * 255]).astype(np.uint8)


if __name__ == "__main__":
    if sys.argv[1] == "--check":
        size = 2048
        atlas, seen, report = bake([(Path(sys.argv[2]), lambda name, u, v: pattern(u, v))], size)
        grid = (np.arange(size) + 0.5) / size
        truth = pattern(*np.meshgrid(grid, grid))
        error = np.abs(atlas - truth)[seen]
        print(f"{sys.argv[2]}: {report['atlas_share_seen']:.1%} of the atlas seen")
        print(f"smooth channels mean error {error[:, :2].mean():.2f} / 255, stripes {error[:, 2].mean():.2f} / 255")
        assert error[:, :2].mean() < 1.0, "atlas coordinates do not round-trip"
        sys.exit()

    out = Path(sys.argv[1])
    arguments = sys.argv[2:]
    size = int(arguments[arguments.index("--size") + 1]) if "--size" in arguments else 4096

    def take(pair):
        shoot, source = (Path(p) for p in pair.split("="))

        def footage(name, u, v):
            for suffix in (".png", ".jpg", ".webp"):
                if (source / (name + suffix)).exists():
                    return cv2.imread(str(source / (name + suffix)), cv2.IMREAD_UNCHANGED)

        return shoot, footage

    # --wear is for denim. Its atlas is about the dye already.
    worn = "--wear" in arguments
    atlas, seen, report = bake([take(a) for a in arguments if "=" in a], size, worn)
    assert report["frames"], "No footage matches a frame of these shoots"
    # Cloth fades paler and creases darker about its dye: pass --bare 50.
    bare = float(arguments[arguments.index("--bare") + 1]) if "--bare" in arguments else BARE
    if worn:
        albedo = np.clip(atlas, 0, 255).astype(np.uint8)
    else:
        albedo, report["tone_rgb"] = neutral(atlas, seen, bare)
    # A garment's dye is the game's. Only the lightness of its footage is kept.
    if "--grey" in arguments:
        albedo = cv2.cvtColor(cv2.cvtColor(albedo, cv2.COLOR_BGR2GRAY), cv2.COLOR_GRAY2BGR)
    out.mkdir(parents=True, exist_ok=True)
    cv2.imwrite(str(out / "albedo.jpg"), albedo, [cv2.IMWRITE_JPEG_QUALITY, 92])
    (out / "bake.json").write_text(json.dumps(report, indent="\t") + "\n")
    bare, spill = (np.mean([f[k] for f in report["frames"]]) for k in ("bare", "spill"))
    print(f"{len(report['frames'])} frames, {report['atlas_share_seen']:.1%} of the atlas seen")
    print(f"outline: {bare:.1%} of the mesh shows backdrop, {spill:.1%} of its surroundings do not")
