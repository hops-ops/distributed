# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88", "scipy==1.15.3"]
# ///
"""Part a photographed head into its skin and the hair that grows on it.

    uv run vesper/footage/grow.py <out> <skin> <beard>

<skin> and <beard> hold what layers.py made of a shaved head and of a bearded one. The
second may be another person's, as both have one atlas. A pixel of a face is skin, hair or
something between: hair that covers part of it. So its colour lies between the two,
and how far along is how much hair there is. Put back together with the hair of the
shoot that gives the photograph again. With another dye it gives another man.

<out> gets albedo.jpg, the skin with no hair on its head, and growth.jpg for the head's
quarter of the atlas: red are the brows and the stubble of the scalp, green is the
beard, and blue how light each hair is, which a light dye would otherwise turn to paint.
The stubble of the jaw is in neither: without a beard a chin is shaved clean. A chest
keeps its hair: nobody dyes it.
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
from fuse import blur, srgb

# Dark brown hair in the flat light of a shoot where bare skin is 0.5: linear BGR.
HAIR = np.array([0.045, 0.05, 0.065], np.float32)
# Texels along the head's quarter: 0.25 mm on a cheek.
GROWTH = 1024


def smoothstep(low, high, x):
    t = np.clip((x - low) / (high - low), 0, 1)
    return t * t * (3 - 2 * t)


def ellipse(at, center, radius, soft):
    """1 inside, 0 outside, on both halves of a face."""
    away = np.hypot((at[0] - center[0]) / radius[0], (at[1] - center[1]) / radius[1])
    return 1 - smoothstep(1, 1 + soft, away)


def above(at, line, soft=0.02):
    """1 on the crown's side of a line, given as pairs of a distance from the middle and a height."""
    return smoothstep(-soft, soft, at[1] - np.interp(at[0], *zip(*line)).astype(np.float32))


def part(color, where, bare):
    """Skin without hair, and the cover of the hair, both linear.

    where: whether hair can grow there. bare: the skin's tone under it.
    """
    way = HAIR - bare
    cover = np.clip(((color - bare) * way).sum(2) / np.maximum((way * way).sum(2), 1e-6), 0, 1)
    cover *= where
    left = 1 - cover[..., None]
    # Between hairs little is left to see of the skin, and what is there is noise.
    trust = smoothstep(0.45, 0.85, left)
    skin = (color - cover[..., None] * HAIR) / np.maximum(left, 0.45)
    # Its hue is that of the skin around. What it seems to have between hairs is noise as well.
    lightness = lambda c: (c @ np.array([0.0722, 0.7152, 0.2126], np.float32))[..., None]
    skin = np.where(cover[..., None] > 0.02, bare * lightness(skin) / np.maximum(lightness(bare), 1e-3), skin)
    return np.clip(trust * skin + (1 - trust) * bare, 0.02, 1.2), cover


def strands(color, sigma):
    """How light each hair is among those around it: linear 0.5 is as light as they are."""
    light = np.log(np.maximum(color.mean(2), 0.01))
    return 0.5 * np.exp(np.clip(1.5 * (light - blur(light, sigma)), -1.5, 0.69))


def tone(color, off, sigma):
    """The colour of the skin around, from where there is nothing on it."""
    weight = 1 - off
    known = blur((color * weight[..., None]).astype(np.float32), sigma), blur(weight.astype(np.float32), sigma)
    mean = known[0] / np.maximum(known[1], 1e-4)[..., None]
    return baker.fill(mean, np.clip(known[1] * 20, 0, 1))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("skin", type=Path)
    parser.add_argument("beard", type=Path)
    args = parser.parse_args()
    shaved = np.load(args.skin / "skin.npz")
    logs = shaved["color"].astype(np.float32)
    size = len(logs)
    half = size // 2
    # Bare skin is linear 0.5. The chest and the arms say what it is best: no
    # stubble, no lips, and no sun on them.
    seen = shaved["seen"]
    logs += np.log(0.5) - np.percentile(logs[seen], 60, axis=0)
    atlas = np.exp(logs)
    head = atlas[half:, :half]
    q = len(head)
    down, across = (np.mgrid[:q, :q].astype(np.float32) + 0.5) / q
    at = np.abs(across - 0.5), down
    lips = ellipse(at, (0, 0.475), (0.046, 0.017), 0.15)
    scalp = above(at, [(0, 0.79), (0.12, 0.79), (0.16, 0.76), (0.22, 0.67), (0.3, 0.66), (0.36, 0.52), (0.5, 0.47)])
    brows = ellipse(at, (0.083, 0.668), (0.062, 0.017), 0.4)
    jaw = above(at, [(0, 0.3), (0.1, 0.32), (0.2, 0.4), (0.28, 0.45)])
    jaw *= 1 - above(at, [(0, 0.52), (0.06, 0.52), (0.12, 0.505), (0.2, 0.54), (0.24, 0.6)])
    jaw *= (1 - lips) * (1 - smoothstep(0.27, 0.29, at[0]))
    # Dark there is shade, or lips, lids and nostrils, and no colour of skin.
    apart = np.clip(
        lips
        + ellipse(at, (0.07, 0.63), (0.045, 0.028), 0.25)
        + ellipse(at, (0, 0.555), (0.055, 0.045), 0.3)
        + ellipse(at, (0.302, 0.605), (0.07, 0.11), 0.15),
        0,
        1,
    )

    forehead = ellipse(at, (0, 0.74), (0.1, 0.03), 0.1) > 0.5
    face = forehead | (ellipse(at, (0.14, 0.58), (0.04, 0.03), 0.1) > 0.5)
    # The shoots leave a face cooler than its neck, and a complexion is one for both.
    cast = np.median(head[face], axis=0)
    head *= 1 + above(at, [(0, 0.3), (0.2, 0.4), (0.5, 0.5)], 0.1)[..., None] * (cast[1] / cast - 1)

    chin = above(at, [(0, 0.34), (0.1, 0.36), (0.2, 0.42), (0.28, 0.47)], 0.06) * (1 - above(at, [(0, 0.48), (0.5, 0.52)], 0.04))

    # Skin that was never seen gets the pores of the forehead, mirrored on and on.
    fine = np.log(head.mean(2))
    fine = (fine - blur(fine, q / 400))[int(0.715 * q) : int(0.765 * q), int(0.41 * q) : int(0.59 * q)]
    pores = np.exp(np.pad(fine, [(0, q - n) for n in fine.shape], mode="symmetric"))[..., None]

    def grown(color, where):
        bare = tone(color, np.clip(where + apart, 0, 1), q / 40)
        # Around a scalp there is only more hair, and below a jaw the shade of the neck.
        for hidden, seen in ((scalp, forehead), (chin, face)):
            bare += hidden[..., None] * (np.median(color[seen], axis=0) - bare)
        bare *= pores
        return part(color, where * (1 - ellipse(at, (0.302, 0.605), (0.07, 0.11), 0.15)), bare)

    kept = np.clip(scalp + brows, 0, 1)
    skin, stubble = grown(head, np.clip(kept + jaw, 0, 1))
    stubble *= kept / np.maximum(kept + jaw, 1e-6)
    bearded = np.exp(cv2.resize(np.load(args.beard / "beard.npz")["color"].astype(np.float32), (size, size), interpolation=cv2.INTER_LINEAR)[half:, :half])
    # The forehead and the cheeks say how the two skins and exposures differ.
    bearded *= np.median(head[face], axis=0) / np.median(bearded[face], axis=0)
    beard = grown(bearded, jaw)[1]
    atlas[half:, :half] = skin
    args.out.mkdir(parents=True, exist_ok=True)
    cv2.imwrite(str(args.out / "albedo.jpg"), srgb(np.log(np.maximum(atlas, 1e-3))).astype(np.uint8), [cv2.IMWRITE_JPEG_QUALITY, 92])
    records = {layer: json.loads((getattr(args, layer) / f"{layer}.json").read_text()) for layer in ("skin", "beard")}
    (args.out / "bake.json").write_text(json.dumps(records, indent="\t") + "\n")
    small = lambda a: cv2.resize(a.astype(np.float32), (GROWTH, GROWTH), interpolation=cv2.INTER_AREA)
    hairs = strands(head, q / 136) * (1 - jaw) + strands(bearded, q / 136) * jaw
    cover = np.dstack([small(hairs), small(beard), small(stubble)])
    # Neither channel may bleed into the other, so no halving of the colours.
    growth = (255 * np.clip(cover, 0, 1) ** (1 / 2.2)).astype(np.uint8)
    cv2.imwrite(str(args.out / "growth.jpg"), growth, [cv2.IMWRITE_JPEG_QUALITY, 88, cv2.IMWRITE_JPEG_SAMPLING_FACTOR, cv2.IMWRITE_JPEG_SAMPLING_FACTOR_444])
