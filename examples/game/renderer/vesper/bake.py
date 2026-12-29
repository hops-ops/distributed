# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Project footage of a capture shoot onto the GNM skin atlas.

    uv run vesper/bake.py <shoot> <footage> <out> [size]
    uv run vesper/bake.py <shoot> --check

<shoot> is a directory written by capture.mjs. <footage> holds one image
per frame, named like the frame. Each skin pixel already knows its atlas
coordinate, so no camera or mesh is read here. --check films a known
pattern through the shoot and reports how well the atlas recovers it.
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


def bake(shoot: Path, footage, size: int):
    """footage(name, u, v) returns a BGR image at any size, or None."""
    record = json.loads((shoot / "shoot.json").read_text())
    color = np.zeros((size, size, 3), np.float64)
    weight = np.zeros((size, size), np.float64)
    frames = []
    for frame in record["frames"]:
        u, v, part, facing = passes(shoot, frame["name"])
        image = footage(frame["name"], u, v)
        if image is None:
            continue
        if image.shape[:2] != part.shape:
            image = cv2.resize(image, part.shape[::-1], interpolation=cv2.INTER_AREA)
        # Stay two pixels inside every part: outlines never match exactly.
        inner = cv2.erode((part == SKIN).astype(np.uint8), np.ones((5, 5), np.uint8)) > 0
        use = inner & (facing > FACING)
        x = np.minimum((u[use] * size).astype(np.intp), size - 1)
        y = np.minimum((v[use] * size).astype(np.intp), size - 1)
        w = facing[use] ** 4
        np.add.at(color, (y, x), image[use] * w[:, None])
        np.add.at(weight, (y, x), w)
        frames.append({"name": frame["name"], "pixels": int(use.sum()), **outline_error(image, part)})
    # Views compete by facing. Any texel a view saw outranks its neighbours.
    seen = weight > 0
    mean = (color / np.maximum(weight, 1e-12)[..., None]).astype(np.float32)
    atlas = np.clip(fill(mean, seen.astype(np.float32)), 0, 255)
    report = {
        "shoot": record["shoot"],
        "model": record["model"],
        "size": size,
        "frames": frames,
        "texels_seen": int(seen.sum()),
        "atlas_share_seen": round(float(seen.mean()), 4),
    }
    return atlas.astype(np.uint8), seen, report


def pattern(u, v):
    """Smooth colour with fine stripes: errors show as blur or as shifts."""
    stripes = 0.5 + 0.5 * np.sin(u * 900) * np.sin(v * 900)
    return np.dstack([u * 255, v * 255, stripes * 255]).astype(np.uint8)


if __name__ == "__main__":
    shoot = Path(sys.argv[1])
    if sys.argv[2] == "--check":
        size = 2048
        atlas, seen, report = bake(shoot, lambda name, u, v: pattern(u, v), size)
        grid = (np.arange(size) + 0.5) / size
        truth = pattern(*np.meshgrid(grid, grid))
        error = np.abs(atlas.astype(np.int16) - truth)[seen]
        print(f"{report['model']} {report['shoot']}: {report['atlas_share_seen']:.1%} of the atlas seen")
        print(f"smooth channels mean error {error[:, :2].mean():.2f} / 255, stripes {error[:, 2].mean():.2f} / 255")
        assert error[:, :2].mean() < 1.0, "atlas coordinates do not round-trip"
    else:
        source, out = Path(sys.argv[2]), Path(sys.argv[3])
        size = int(sys.argv[4]) if len(sys.argv) > 4 else 4096

        def footage(name, u, v):
            for suffix in (".png", ".jpg", ".webp"):
                if (source / (name + suffix)).exists():
                    return cv2.imread(str(source / (name + suffix)), cv2.IMREAD_COLOR)

        atlas, seen, report = bake(shoot, footage, size)
        assert report["frames"], f"No footage in {source} matches a frame of {shoot}"
        out.mkdir(parents=True, exist_ok=True)
        cv2.imwrite(str(out / "albedo.png"), atlas)
        cv2.imwrite(str(out / "seen.png"), seen.astype(np.uint8) * 255)
        (out / "bake.json").write_text(json.dumps(report, indent="\t") + "\n")
        drift = np.mean([f["outline_px"] for f in report["frames"]])
        print(f"{len(report['frames'])} frames, {report['atlas_share_seen']:.1%} of the atlas seen, outline drift {drift:.1f} px")
