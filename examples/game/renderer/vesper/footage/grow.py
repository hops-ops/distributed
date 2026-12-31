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

A painter who sees no brows on a mesh puts them where it likes. `brow` in bake.json says
where, and ../strands.mjs grows the model's own brows there.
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

# The level of bare skin, linear. The game doubles it.
BARE = 0.55
# Dark brown hair in the flat light of a shoot where bare skin is about 0.5: linear BGR.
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
    left = 1 - cover[..., None]
    # Between hairs little is left to see of the skin, and what is there is noise.
    trust = smoothstep(0.45, 0.85, left)
    skin = (color - cover[..., None] * HAIR) / np.maximum(left, 0.45)
    # Its hue is that of the skin around. What it seems to have between hairs is noise as well.
    lightness = lambda c: (c @ np.array([0.0722, 0.7152, 0.2126], np.float32))[..., None]
    skin = np.where(cover[..., None] > 0.02, bare * lightness(skin) / np.maximum(lightness(bare), 1e-3), skin)
    clean = np.clip(trust * skin + (1 - trust) * bare, 0.02, 1.2)
    return color + where[..., None] * (clean - color), cover * where


def strands(color, sigma):
    """How light each hair is among those around it: linear 0.5 is as light as they are."""
    light = np.log(np.maximum(color.mean(2), 0.01))
    return 0.5 * np.exp(np.clip(1.5 * (light - blur(light, sigma)), -1.5, 0.69))


def ridge(color, bare, side):
    """Where a brow lies: distance from the middle, height and half its width at every
    0.005 of the head's quarter, from the nose out."""
    q = len(color)
    # Shade is not as dark as this.
    hair = smoothstep(0.5, 0.7, 1 - blur(color.mean(2), 2) / bare)
    found = {}
    for way in (1, -1):
        x, middle, reach = 0.07, 0.673, 0.024
        while 0.01 < x < 0.17:
            column = int((0.5 + side * x) * q)
            low = int((middle - reach) * q)
            line = hair[low : int((middle + reach) * q), column - 5 : column + 6].mean(1)
            if line.max() < 0.5:
                break
            y = (low + np.arange(len(line)) + 0.5) / q
            middle = float((line * y).sum() / line.sum())
            half = 1.7 * float(np.sqrt((line * (y - middle) ** 2).sum() / line.sum()))
            found[round(x, 3)] = [round(x, 3), round(middle, 4), round(half, 4)]
            x, reach = x + 0.005 * way, 0.016
    line = np.array([found[x] for x in sorted(found)])
    assert len(line) > 12, "no brow found"
    # A few hairs more or less make no bend.
    line[1:-1, 1:] = (line[:-2, 1:] + 2 * line[1:-1, 1:] + line[2:, 1:]) / 4
    return line.round(4)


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
    q = half
    down, across = (np.mgrid[:q, :q].astype(np.float32) + 0.5) / q
    at = np.abs(across - 0.5), down
    forehead = ellipse(at, (0, 0.74), (0.1, 0.03), 0.1) > 0.5
    face = forehead | (ellipse(at, (0.14, 0.58), (0.04, 0.03), 0.1) > 0.5)
    # Lips are redder than the face, and some reach further down than others. Shade is as
    # red, but much darker.
    soft = blur(logs[half:, :half], q / 500)
    soft -= np.median(soft[face], axis=0)
    lips = smoothstep(0.15, 0.3, soft[..., 2] - soft[..., 1]) * smoothstep(-0.9, -0.5, soft.mean(2))
    lips *= ellipse(at, (0, 0.468), (0.047, 0.021), 0.15)
    lips = np.maximum(lips, ellipse(at, (0, 0.475), (0.046, 0.017), 0.15))
    # Where hair can grow on either head. The colour says whether it does.
    scalp = above(at, [(0, 0.775), (0.08, 0.775), (0.12, 0.745), (0.17, 0.68), (0.2, 0.65), (0.3, 0.64), (0.36, 0.52), (0.5, 0.47)])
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

    # The bare skin of the face says what the actor's complexion is.
    logs += np.log(BARE) - np.median(logs[half:, :half][face], axis=0)
    # A painter makes legs darker than arms and a neck warmer than a face, and one
    # complexion is for all of them. What is wider than a hand is not skin's own. Only a
    # head keeps it, since there it is stubble and brows.
    small = lambda a: cv2.resize(a.astype(np.float32), (512, 512), interpolation=cv2.INTER_AREA)
    # What no view saw is only a guess from its surroundings.
    sure = small(shaved["seen"])[..., None] + 0.01
    wide = blur(small(logs) * sure, 512 / 24) / blur(sure, 512 / 24)[..., None]
    even = 0.75 * (np.log(BARE) - cv2.resize(wide, (size, size), interpolation=cv2.INTER_LINEAR))
    even[half:, :half] *= 1 - above(at, [(0, 0.3), (0.2, 0.4), (0.5, 0.5)], 0.1)[..., None]
    logs += even
    # Skin is not cooler than bare skin. What is has the shine of a lamp on it, or hair.
    cool = 0.4 * np.maximum(logs[..., 0] - logs[..., 2], 0)
    logs[..., 0] -= cool
    logs[..., 2] += cool
    atlas = np.exp(logs)
    head = atlas[half:, :half]

    brow = {}
    brows, around = np.zeros((2, q, q), np.float32)
    for name, side in (("right", -1), ("left", 1)):
        line = ridge(head, np.median(head[forehead].mean(1)), side)
        brow[name] = line.tolist()
        x = side * (across - 0.5)
        middle, wide = (np.interp(x, line[:, 0], line[:, k]).astype(np.float32) for k in (1, 2))
        beside = np.maximum(line[0, 0] - x, x - line[-1, 0])
        away = np.abs(down - middle)
        # A brow is thinner than the photograph has it, most at the temple: the strands grow
        # in it as well.
        thin = 0.85 - 0.45 * smoothstep(0.3, 0.9, (x - line[0, 0]) / (line[-1, 0] - line[0, 0]))
        brows += thin * (1 - smoothstep(0, 0.007, away - wide - 0.003)) * (1 - smoothstep(0, 0.012, beside)) * (x > 0)
        # Few hairs and the shade of the socket lie around a brow, and end nowhere sharply.
        around += (1 - smoothstep(0.012, 0.032, away)) * (1 - smoothstep(0.01, 0.04, beside)) * (x > 0)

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

    skin, stubble = grown(head, np.clip(scalp + around + jaw, 0, 1).astype(np.float32))
    # What covers little there is shade.
    stubble = stubble * scalp / np.maximum(scalp + around + jaw, 1e-6) + np.clip(1.25 * stubble - 0.25, 0, 1) * brows
    # The light of the game shades a socket and the side of a nose again. The shade of a
    # socket is brown as well.
    fold = blur(skin, q / 340), tone(skin, apart, q / 40)
    deep = 0.85 * ellipse(at, (0.075, 0.625), (0.075, 0.042), 0.5)[..., None] * np.minimum(np.log(fold[0] / fold[1]), 0)
    beside = 0.65 * ellipse(at, (0, 0.555), (0.05, 0.04), 0.6)[..., None] * np.minimum(np.log(fold[0].mean(2) / fold[1].mean(2)), 0)[..., None]
    skin /= np.exp((1 - lips)[..., None] * np.minimum(deep, beside))
    # The skin between nose and lip has patches of light as well, in a colour of their own.
    under = 0.8 * ellipse(at, (0, 0.508), (0.045, 0.02), 0.5) * (1 - lips)
    skin *= (tone(skin, apart, q / 40) / blur(skin, q / 200)) ** under[..., None]
    # The lower lip shines in the photograph, and is as pale as the lamp there. Where the
    # lips touch nobody has seen them. The reddest third says what colour they are.
    wet = np.log(blur(skin, q / 200))
    red = wet[..., 2] - wet[..., 1]
    mouth = lips > 0.9
    own = wet[mouth & (red > np.quantile(red[mouth], 0.67))].mean(0)
    hidden = blur((shaved["seen"][half:, :half] == 0).astype(np.float32), q / 200)[..., None]
    skin += lips[..., None] * hidden * (np.exp(own) * pores - skin)
    lower = lips * smoothstep(0.478, 0.472, down)
    skin /= np.exp(0.8 * lower[..., None] * (1 - hidden) * np.maximum(wet - own, 0))
    # The painted eye is not quite where the model's is, and lies on the edge of the lids
    # with its lashes. They are flesh, darker and less yellow than a cheek, and wet and red
    # at the nose. The roots of the upper lashes are a line that ends beyond the corner.
    slit = np.hypot((at[0] - 0.0735) / 0.0235, (down - 0.6275) / 0.0185)
    edge = np.maximum(1 - smoothstep(1.35, 2, slit), ellipse(at, (0.11, 0.642), (0.024, 0.016), 0.4))
    flesh = np.array([0.94, 0.86, 0.91], np.float32) ** (1 - smoothstep(1.2, 2, slit))[..., None]
    flesh *= np.array([0.66, 0.62, 0.9], np.float32) ** ((1 - smoothstep(0.9, 1.15, slit)) * smoothstep(0.058, 0.053, at[0]))[..., None]
    root = np.exp(-(((slit - 1) / 0.1) ** 2)) * smoothstep(0.625, 0.633, down) * smoothstep(0.05, 0.062, at[0]) * smoothstep(0.097, 0.084, at[0])
    skin += edge[..., None] * (tone(skin, np.maximum(apart, edge), q / 60) * pores * flesh - skin)
    # The creases below it were painted for another light, and stand as a line in profile.
    trough = 0.55 * ellipse(at, (0.065, 0.591), (0.036, 0.016), 0.7)[..., None]
    skin += trough * (tone(skin, np.maximum(apart, trough[..., 0]), q / 60) * pores - skin)
    skin *= np.array([0.3, 0.32, 0.4], np.float32) ** root[..., None]
    bearded = np.exp(cv2.resize(np.load(args.beard / "beard.npz")["color"].astype(np.float32), (size, size), interpolation=cv2.INTER_LINEAR)[half:, :half])
    # The forehead and the cheeks say how the two skins and exposures differ.
    bearded *= np.median(head[face], axis=0) / np.median(bearded[face], axis=0)
    beard = grown(bearded, jaw)[1]
    atlas[half:, :half] = skin
    args.out.mkdir(parents=True, exist_ok=True)
    cv2.imwrite(str(args.out / "albedo.jpg"), srgb(np.log(np.maximum(atlas, 1e-3))).astype(np.uint8), [cv2.IMWRITE_JPEG_QUALITY, 92])
    records = {"brow": brow} | {layer: json.loads((getattr(args, layer) / f"{layer}.json").read_text()) for layer in ("skin", "beard")}
    (args.out / "bake.json").write_text(json.dumps(records, indent="\t") + "\n")
    shrunk = lambda a: cv2.resize(a.astype(np.float32), (GROWTH, GROWTH), interpolation=cv2.INTER_AREA)
    hairs = strands(head, q / 136)
    hairs += jaw * (strands(bearded, q / 136) - hairs)
    cover = np.dstack([shrunk(hairs), shrunk(beard), shrunk(stubble)])
    # Neither channel may bleed into the other, so no halving of the colours.
    growth = (255 * np.clip(cover, 0, 1) ** (1 / 2.2)).astype(np.uint8)
    cv2.imwrite(str(args.out / "growth.jpg"), growth, [cv2.IMWRITE_JPEG_QUALITY, 88, cv2.IMWRITE_JPEG_SAMPLING_FACTOR, cv2.IMWRITE_JPEG_SAMPLING_FACTOR_444])
