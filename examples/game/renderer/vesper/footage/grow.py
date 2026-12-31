# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88", "scipy==1.15.3"]
# ///
"""Part a photographed head into its skin and the hair that grows on it.

    uv run vesper/footage/grow.py <out> <skin> <beard> <shoot> <painted>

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

A painter puts eyes and brows some millimetres from where the mesh has them. <shoot> and
<painted> are the passes and the pictures of a head. eyes.json in <out> has places in one of
these pictures, and where the mesh has the same place there, both read off by eye: the edges
of the lids, the corners and the brows. Lids, lashes and brows come from there, moved.
`brow` in bake.json says where a brow is then, and ../strands.mjs grows the model's own there.
"""

import argparse
import json
import sys
from pathlib import Path

import cv2
import numpy as np
from scipy.interpolate import LinearNDInterpolator, RBFInterpolator
from scipy.spatial import cKDTree

sys.path.insert(0, str(Path(__file__).parent))
sys.path.insert(1, str(Path(__file__).parent.parent))

import bake as baker
from fuse import blur, srgb
from fuse import logs as as_logs
from layers import spread

# The level of bare skin, linear. The game doubles it.
BARE = 0.55
# Dark brown hair in the flat light of a shoot where bare skin is about 0.5: linear BGR.
HAIR = np.array([0.045, 0.05, 0.065], np.float32)
# The inside of a lid, linear BGR.
FLESH = np.array([0.24, 0.25, 0.42], np.float32)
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
    # Shade is not as dark as this, or as dark beside it: a brow is narrower.
    soft = blur(color.mean(2), 2)
    beside = cv2.morphologyEx(soft, cv2.MORPH_CLOSE, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (q // 28, q // 28)))
    hair = smoothstep(0.45, 0.65, 1 - soft / np.minimum(bare, beside))
    found = {}
    for way in (1, -1):
        x, middle, reach = 0.07, 0.68, 0.024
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


def moved(head, shoot, painted, marks):
    """The head's quarter with what is around the eyes and the mouth from one picture, each
    place of it where the mesh has it. All in logarithms."""
    q = len(head)
    u, v, part, _ = baker.passes(shoot, marks["view"])
    picture = as_logs(cv2.imread(str(painted / f"{marks['view']}.png"))[..., :3])
    pixel = len(u) / 1536
    # One on or behind the edge of a lid has the flesh from a millimetre before it: the
    # painter's edge is not quite there.
    ball = part == 2
    skin = (part == 1) & (cv2.dilate(ball.astype(np.uint8), np.ones((5, 5), np.uint8)) == 0)
    everywhere = np.dstack(np.meshgrid(*[np.arange(len(u)) + 0.5] * 2))
    out = head.copy()

    def bent(pairs, centers, reach, inside, flesh, much=1, line=1):
        """What lies within `reach` pixels of the centers. What no picture shows, and `line` texels
        across its edge, is as `much` flesh, and the rest is what is seen `inside` of the edge."""
        away = lambda at: np.min([np.linalg.norm((at - c) / reach, axis=-1) for c in centers], axis=0)
        turns = np.linspace(0, 2 * np.pi, 24, endpoint=False)
        still = np.concatenate([c + reach * np.stack([np.cos(turns), np.sin(turns)], 1) for c in centers])
        still = still[away(still) > 0.99]
        shift = RBFInterpolator(
            np.r_[pairs[:, 2:], still], np.r_[pairs[:, :2] - pairs[:, 2:], 0 * still], smoothing=2, kernel="thin_plate_spline"
        )
        # Which pixel shows a texel.
        y, x = np.nonzero(skin & (away(everywhere) < 1.3))
        places = np.stack([2 * u[y, x], 2 * v[y, x] - 1], 1) * q - 0.5
        pixels = np.stack([x, y], 1) + 0.5
        low, high = places.min(0).astype(int), places.max(0).astype(int)
        box = np.s_[low[1] : high[1], low[0] : high[0]]
        texels = np.stack(np.mgrid[box][::-1], -1).reshape(-1, 2).astype(float)
        seen = LinearNDInterpolator(places, pixels)(texels)
        off, near = cKDTree(places).query(texels)
        hidden = (off > 1.2 * np.sqrt(4 * np.median(spread(u, v, q)[y, x]))) | np.isnan(seen[:, 0])
        seen[hidden] = pixels[near[hidden]] + inside(pixels[near[hidden]])
        share = (1 - smoothstep(0.75, 1, away(seen))).reshape(high[1] - low[1], -1)
        from_ = (seen + shift(seen)).reshape(*share.shape, 2).astype(np.float32) - 0.5
        around = cv2.remap(picture, from_[..., 0], from_[..., 1], cv2.INTER_CUBIC)
        # The picture has the light of its shoot, and the map no longer has it.
        both = np.exp(-(((share - 0.4) / 0.2) ** 2)) * (share > 0)
        light = blur((head[box] - around) * both[..., None], q / 40) / (blur(both.astype(np.float32), q / 40)[..., None] + 1e-4)
        behind = cv2.dilate(hidden.reshape(share.shape).astype(np.float32), np.ones((line, line), np.uint8))
        around += much * cv2.GaussianBlur(behind, (0, 0), 1)[..., None] * (flesh(light) - around)
        out[box] += share[..., None] * (around + light - out[box])

    eyes = np.array(marks["marks"])
    right = eyes[:, 2] < eyes[:, 2].mean()
    balls = np.argwhere(ball)[:, ::-1] + 0.5
    centers = [balls[side].mean(0) for side in (balls[:, 0] < eyes[:, 2].mean(), balls[:, 0] > eyes[:, 2].mean())]

    def outward(edge):
        way = edge - np.where(edge[:, :1] < eyes[:, 2].mean(), *centers)
        return way / np.linalg.norm(way, axis=1)[:, None] * pixel

    # Of an eye with its brow, in pixels. Around it, all is where the painter has it. What no
    # view of a face shows of a lid is flesh, and not the lashes before it.
    middles = [eyes[side, 2:].mean(0) for side in (right, ~right)]
    bent(eyes, middles, np.array([98, 66]) * pixel, outward, lambda light: np.log(FLESH) - light, much=0.8)
    lips = np.concatenate([marks["mouth"][line] for line in ("top", "over", "under", "low")])
    inside = cv2.fillPoly(np.zeros(u.shape, np.uint8), [(outline(marks)[:, :2] * pixel).round().astype(np.int32)], 1) > 0
    own = np.median(picture[inside], axis=0)
    # Where lips meet, the mesh has a dark line of its own.
    bent(lips, [lips[:, 2:].mean(0)], np.array([122, 62]) * pixel, np.zeros_like, lambda _: own, line=9)
    return out


def outline(marks):
    """Around both lips, in the picture and on the mesh."""
    return np.concatenate([marks["mouth"]["top"], marks["mouth"]["low"][::-1]])


def mouth(shoot, marks, q):
    """The lips of the mesh in the head's quarter, with all of them that a closed mouth hides."""
    u, v, part, _ = baker.passes(shoot, marks["view"])
    y, x = np.nonzero(part == 1)
    rim = outline(marks)[:, 2:] * len(u) / 1536
    near = cKDTree(np.stack([x, y], 1) + 0.5).query(rim)[1]
    places = np.stack([2 * u[y, x], 2 * v[y, x] - 1], 1)[near] * q
    return blur(cv2.fillPoly(np.zeros((q, q), np.float32), [places.round().astype(np.int32)], 1), q / 700)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("skin", type=Path)
    parser.add_argument("beard", type=Path)
    parser.add_argument("shoot", type=Path)
    parser.add_argument("painted", type=Path)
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
    marks = json.loads((args.out / "eyes.json").read_text())
    lips = mouth(args.shoot, marks, q)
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
    logs[half:, :half] = moved(logs[half:, :half], args.shoot, args.painted, marks)
    atlas = np.exp(logs)
    head = atlas[half:, :half]

    # Beside a nose the skin is nearly as dark as the ends of a brow, but redder: hair is not
    # red, or darker than any shade. The lids have dark lines as well.
    bald = np.median(head[forehead].mean(1))
    near = blur(head, q / 500)
    red = np.log(near[..., 2] / near[..., 1])
    shade = smoothstep(0.1, 0.22, red - np.median(red[forehead])) * smoothstep(0.17, 0.25, near.mean(2) / bald)
    lids = np.hypot((at[0] - 0.0735) / 0.0235, (down - 0.6275) / 0.0185)
    shade = np.maximum(shade, 1 - smoothstep(1.4, 1.7, lids))
    # Where hair ends in shade it ends as softly as anywhere.
    soft_shade = blur(shade, q / 150)
    brow = {}
    brows, around = np.zeros((2, q, q), np.float32)
    for name, side in (("right", -1), ("left", 1)):
        line = ridge(head + shade[..., None] * (bald - head), bald, side)
        # The line holds only what is thick with hair. A quarter more of it is thin.
        line[:, 2] *= 1.25
        brow[name] = line.tolist()
        x = side * (across - 0.5)
        middle, wide = (np.interp(x, line[:, 0], line[:, k]).astype(np.float32) for k in (1, 2))
        beside = np.maximum(line[0, 0] - x, x - line[-1, 0])
        away = np.abs(down - middle)
        # Its head and its tail are single hairs, which the line leaves out.
        own = smoothstep(0.7, 1.2, away / wide) * soft_shade
        brows += (1 - smoothstep(0.002, 0.012, away - wide)) * (1 - smoothstep(0.004, 0.028, beside)) * (1 - own) * (x > 0)
        # Few hairs and the shade of the socket lie around a brow, and end nowhere sharply.
        around += (1 - smoothstep(0.012, 0.032, away)) * (1 - smoothstep(0.01, 0.04, beside)) * (x > 0)

    around *= 1 - soft_shade
    # Its ends let the skin through: how much of it at the nose and at the temple.
    near, far = marks.get("bare", (0, 0.3))
    outward = smoothstep(0.055, 0.1, at[0])
    brows *= 1 - near * (1 - outward) - far * outward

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

    # No skin around an eye is lighter than a forehead: what is has the lamp on it.
    around_eyes = 1 - smoothstep(1.7, 2.6, lids)
    head = head / np.exp(around_eyes * np.maximum(np.log(blur(head, 1).mean(2) / bald) + 0.1, 0))[..., None]
    skin, stubble = grown(head, np.clip(scalp + around + jaw, 0, 1).astype(np.float32))
    # Between the hairs of a brow there is no skin to see, only their shine, and its edge is
    # neither hair nor skin.
    under = cv2.dilate(brows, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (q // 80, q // 80)))
    under = np.clip(1.5 * blur(under, q / 500), 0, 1)[..., None]
    skin += under * (tone(skin, np.clip(apart + under[..., 0], 0, 1), q / 40) * pores - skin)
    # The painter's lids are lower than the mesh's, and the roots of the lashes would cover
    # half of ours. Hairs grow there (strands.mjs), so between them it is bare, and so is the
    # outer corner, where the picture has the tips of its lashes.
    above_eye = (down - 0.6275) / 0.0185
    lid = smoothstep(1.08, 1.2, lids) * (1 - smoothstep(1.32, 1.52, lids)) * smoothstep(-0.1, 0.3, above_eye)
    lid = np.maximum(lid, ellipse(at, (0.106, 0.6255), (0.016, 0.0115), 0.6) * smoothstep(1.02, 1.12, lids))
    skin += 0.8 * lid[..., None] * (tone(skin, apart, q / 40) * np.float32([0.7, 0.74, 0.86]) * pores - skin)
    # Below, the lashes and folds of the picture have their light and shade in them.
    bag = smoothstep(1.1, 1.3, lids) * (1 - smoothstep(2.2, 3, lids)) * smoothstep(0.1, -0.3, above_eye)
    skin *= (blur(skin, q / 200) / skin) ** (0.45 * bag[..., None])
    # The lashes themselves would lie across those that grow there, as specks.
    lash = smoothstep(1.04, 1.12, lids) * (1 - smoothstep(1.36, 1.6, lids)) * smoothstep(0.1, -0.3, above_eye)
    lash *= smoothstep(0.053, 0.062, at[0])
    between = blur(np.maximum(skin, blur(skin, q / 250)), q / 250)
    skin += 0.9 * lash[..., None] * (between * pores - skin)
    # The rim that the lower lid stands on is wet flesh. That of the upper lid lies in the
    # shade of its lashes, and the picture has a black line there, which is the lashes.
    rim = smoothstep(0.92, 1, lids) * (1 - smoothstep(1.08, 1.18, lids)) * smoothstep(0, -0.4, above_eye)
    skin += 0.6 * rim[..., None] * (np.float32([0.34, 0.35, 0.44]) * pores - skin)
    rim = smoothstep(0.86, 0.94, lids) * (1 - smoothstep(1.08, 1.2, lids)) * smoothstep(-0.45, -0.1, above_eye)
    rim *= smoothstep(0.053, 0.062, at[0])
    skin += 0.9 * rim[..., None] * (np.float32([0.2, 0.22, 0.31]) * pores - skin)
    # The corner is brown from there on, the less the further out.
    corner = smoothstep(0.086, 0.1, at[0]) * (1 - smoothstep(1, 2, lids))
    skin *= np.float32([0.5, 0.57, 0.7]) ** corner[..., None]
    # What covers little there is shade.
    stubble = stubble * scalp / np.maximum(scalp + around + jaw, 1e-6) + np.clip(1.25 * stubble - 0.25, 0, 1) * brows
    # The light of the game shades a socket and the side of a nose again. The shade of a
    # socket is brown as well. A crease and the roots of lashes are dark in any light.
    fold = blur(skin, q / 340), tone(skin, apart, q / 40)
    # Above the eye and beside it that is all of it. Below, half is the colour of the skin.
    much = 0.5 + 0.5 * smoothstep(-0.6, 0.3, above_eye)
    hollow = np.maximum(much * ellipse(at, (0.06, 0.637), (0.1, 0.045), 0.5), 0.9 * ellipse(at, (0.04, 0.59), (0.035, 0.022), 0.5))
    deep = hollow[..., None] * np.minimum(np.log(blur(skin, q / 80) / tone(skin, np.maximum(apart, hollow), q / 40)), 0)
    beside = 0.65 * ellipse(at, (0, 0.555), (0.05, 0.04), 0.6)[..., None] * np.minimum(np.log(fold[0].mean(2) / fold[1].mean(2)), 0)[..., None]
    skin /= np.exp((1 - lips)[..., None] * np.minimum(deep, beside))
    # The painter's fold behind a wing can be a hard line beside the mesh's, which the shader
    # draws. A soft one stays.
    wing = ellipse(at, (0.053, 0.532), (0.011, 0.024), 0.5)
    line = np.log(blur(skin, 1) / tone(skin, np.maximum(apart, wing), q / 60))
    skin /= np.exp(wing[..., None] * np.minimum(line + 0.4, 0))
    # The skin between nose and lip has patches of light as well, in a colour of their own.
    # So has the hollow below the lower one.
    below = np.maximum(0.8 * ellipse(at, (0, 0.508), (0.045, 0.02), 0.5), 0.6 * ellipse(at, (0, 0.443), (0.05, 0.02), 0.5)) * (1 - lips)
    skin *= (tone(skin, apart, q / 40) / tone(skin, lips, q / 200)) ** below[..., None]
    # The edge of a lip catches the lamp, and so does a corner of the mouth, in yellow.
    beside = 0.8 * ellipse(at, (0, 0.48), (0.1, 0.05), 0.4) * (1 - lips)
    off = np.log(tone(skin, lips, q / 500) / tone(skin, apart, q / 40))
    off -= np.minimum(off.mean(2), 0)[..., None]
    skin /= np.exp(beside[..., None] * off)
    # The lower lip shines in the photograph and the upper one is in its own shade. Of both
    # only the creases stay, on one colour. Light bleeds red inside them, and little but that
    # gets to the upper one, which faces down.
    wet = np.log(tone(skin, 1 - lips, q / 600))
    crease = (np.log(skin) - wet).mean(2)
    own = np.median(wet[lips > 0.9], axis=0) + np.float32([0.28, 0.2, 0]) + 0.42 * smoothstep(0.468, 0.477, down)[..., None]
    skin *= np.exp(0.85 * lips[..., None] * (own + crease[..., None] - np.log(skin)))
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
    # A brow is lighter than a scalp.
    hairs = strands(head, q / 136) * (1 + 0.6 * brows)
    hairs += jaw * (strands(bearded, q / 136) - hairs)
    cover = np.dstack([shrunk(hairs), shrunk(beard), shrunk(stubble)])
    # Neither channel may bleed into the other, so no halving of the colours.
    growth = (255 * np.clip(cover, 0, 1) ** (1 / 2.2)).astype(np.uint8)
    cv2.imwrite(str(args.out / "growth.jpg"), growth, [cv2.IMWRITE_JPEG_QUALITY, 88, cv2.IMWRITE_JPEG_SAMPLING_FACTOR, cv2.IMWRITE_JPEG_SAMPLING_FACTOR_444])
