# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Project footage of capture shoots onto the GNM skin atlas.

    uv run vesper/bake.py <out> <shoot>=<footage> [<shoot>=<footage> ...] [--size N]
    uv run vesper/bake.py --check <shoot>

<shoot> is a directory written by capture.mjs. <footage> holds one image
per frame, named like the frame; transparent pixels are left out. Each skin
pixel already knows its atlas coordinate, so no camera or mesh is read
here. The result is a skin set:
albedo.jpg with the actor's own tone divided out, normal.png, roughness.png
and bake.json. --check films a known pattern through one shoot and reports
how well the atlas recovers it.
"""

import json
import sys
from pathlib import Path

import cv2
import numpy as np

SKIN = 1
# Grazing surfaces stretch a pixel over many texels and sit on the outline,
# where footage is least likely to match the mesh.
FACING = 0.3
# The actor's median skin lands here: linear 0.5. The game doubles the
# atlas and multiplies it by the chosen tone, so brighter skin has headroom.
NEUTRAL = 188


def passes(shoot: Path, name: str):
    atlas = cv2.imread(str(shoot / f"{name}.atlas.png"), cv2.IMREAD_UNCHANGED)
    assert atlas is not None and atlas.dtype == np.uint16, name
    v, u, part, facing = atlas[..., 1], atlas[..., 2], atlas[..., 0], atlas[..., 3]
    return u / 65535.0, v / 65535.0, part, facing / 65535.0


def outline_error(image, part):
    """Compare the person in the footage with the mesh outline, in pixels."""
    h, w = part.shape
    border = np.concatenate([image[:8].reshape(-1, 3), image[-8:].reshape(-1, 3)])
    away = np.linalg.norm(image.astype(np.float32) - np.median(border, 0), axis=2)
    person = cv2.morphologyEx((away > 40).astype(np.uint8), cv2.MORPH_OPEN, np.ones((5, 5), np.uint8))
    mesh = (part > 0).astype(np.uint8)
    union = np.count_nonzero(person | mesh)
    edge = cv2.Canny(mesh * 255, 50, 150) > 0
    if not person.any() or not edge.any():
        return {"overlap": 0.0, "outline_px": float(max(h, w))}
    drift = cv2.distanceTransform(1 - cv2.Canny(person * 255, 50, 150) // 255, cv2.DIST_L2, 3)
    return {
        "overlap": round(np.count_nonzero(person & mesh) / union, 4),
        "outline_px": round(float(drift[edge].mean()), 2),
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


def bake(takes, size: int):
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
            use = inner & (facing > FACING)
            if image.shape[2] == 4:
                use &= image[..., 3] == 255
                image = image[..., :3]
            # A view counts for more where it faces the skin squarely, where
            # one pixel covers few texels, and away from the frame's edge.
            uy, ux = np.gradient(u * size)
            vy, vx = np.gradient(v * size)
            spread = np.maximum(np.abs(ux * vy - uy * vx), 0.05)
            rows, cols = np.mgrid[:h, :w]
            edge = np.clip(np.minimum(np.minimum(rows, h - 1 - rows), np.minimum(cols, w - 1 - cols)) / 96, 0.02, 1)
            # The fourth power lets the best view of a texel win almost alone:
            # averaging views that differ by a pixel would blur pores and hair.
            share = ((facing**8 * edge / spread)[use]) ** 4
            x = np.minimum((u[use] * size).astype(np.intp), size - 1)
            y = np.minimum((v[use] * size).astype(np.intp), size - 1)
            np.add.at(color, (y, x), image[use] * share[:, None])
            np.add.at(weight, (y, x), share)
            frames.append(
                {"shoot": record["shoot"], "name": frame["name"], "pixels": int(use.sum()), **outline_error(image, part)}
            )
    # Views compete with each other. Any texel a view saw outranks its neighbours.
    seen = weight > 0
    mean = (color / np.where(seen, weight, 1)[..., None]).astype(np.float32)
    atlas = np.clip(fill(mean, seen.astype(np.float32)), 0, 255)
    report = {
        "size": size,
        "frames": frames,
        "texels_seen": int(seen.sum()),
        "atlas_share_seen": round(float(seen.mean()), 4),
    }
    return atlas, seen, report


def skin_set(atlas, seen):
    """Split flat-lit footage into the maps the game shades with.

    Only the colour is measured. Relief and roughness are read off it:
    fine dark detail is taken as pits and hair, redder skin as smoother.
    """
    tone = np.median(atlas[seen], axis=0)
    albedo = np.clip(atlas * (NEUTRAL / tone), 0, 255)
    luma = cv2.cvtColor(albedo.astype(np.uint8), cv2.COLOR_BGR2GRAY).astype(np.float32) / 255
    soft = lambda a, s: cv2.GaussianBlur(a, (0, 0), s)
    height = (luma - soft(luma, 2)) + 0.6 * (soft(luma, 2) - soft(luma, 8))
    # glTF tangent space: red to the right, green up the image, blue outward.
    dx = cv2.Sobel(height, cv2.CV_32F, 1, 0, ksize=3) * 6
    dy = cv2.Sobel(height, cv2.CV_32F, 0, 1, ksize=3) * 6
    normal = np.dstack([np.ones_like(dx), dy, -dx])  # BGR
    normal /= np.linalg.norm(normal, axis=2, keepdims=True)
    red = (albedo[..., 2] - albedo[..., 1]) / 255
    rough = 0.58 - 0.9 * (luma - soft(luma, 16)) - 0.8 * np.maximum(red - 0.1, 0)
    return (
        albedo.astype(np.uint8),
        (normal * 127.5 + 127.5).astype(np.uint8),
        (np.clip(soft(rough, 1.5), 0.3, 0.85) * 255).astype(np.uint8),
        [round(float(c), 1) for c in tone[::-1]],
    )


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

    atlas, seen, report = bake([take(a) for a in arguments if "=" in a], size)
    assert report["frames"], "No footage matches a frame of these shoots"
    albedo, normal, roughness, tone = skin_set(atlas, seen)
    out.mkdir(parents=True, exist_ok=True)
    cv2.imwrite(str(out / "albedo.jpg"), albedo, [cv2.IMWRITE_JPEG_QUALITY, 92])
    cv2.imwrite(str(out / "normal.png"), normal)
    cv2.imwrite(str(out / "roughness.png"), roughness)
    cv2.imwrite(str(out / "seen.png"), seen.astype(np.uint8) * 255)
    report["tone_rgb"] = tone
    (out / "bake.json").write_text(json.dumps(report, indent="\t") + "\n")
    drift = np.mean([f["outline_px"] for f in report["frames"]])
    print(f"{len(report['frames'])} frames, {report['atlas_share_seen']:.1%} of the atlas seen, outline drift {drift:.1f} px")
