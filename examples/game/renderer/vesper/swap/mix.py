# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Put parts of a photograph into our render, or of our render into the photograph.

    uv run vesper/swap/mix.py <shots> <held|free> [--into photograph [--base <mixed>]] [--look <sheet.jpg>]

<shots> is what shoot.sh and photograph.py wrote. Writes mixed/<set>/<n>-<condition>.png, or
mixed/into-<set>/ for the photograph with parts of ours. That needs <set>/ears.json, written by
eye: for each picture its ears, each as [our top, our lobe, the photograph's top, its lobe] in
pixels. Nothing but hair and clothes brings an outline of its own: all else stays inside both
heads. The conditions are

    untouched  the picture that the parts go into
    seam       a part of the same picture, taken again: only the seam is new
    other      the whole of the other picture (only of the photograph: ours is found out anyway)

and one for each of the PARTS. A part is moved to where the picture has it, bent a little at
its border, given the picture's colour along the border and blended in over several scales.
What a judge finds in a part and not in the seam should be the part.
"""

import argparse
import json
from pathlib import Path

import cv2
import numpy as np

# Pixels to a millimetre of a face in the creator, at 1536 pixels.
MM = 1536 / (24 * (0.98 * 1.82 / 1.8 * 1.898 / 0.085))
# The eyes are with lids and brows, the nose with the cheeks, the mouth with the skin around
# the lips, and the hair with the forehead. A jaw has its shadow on the neck: without that it
# is a mask laid on it, whatever it looks like. So it is in no part but the face.
PARTS = ("ears", "hair", "eyes", "nose", "mouth", "neck", "clothes", "face")
OWN = ("hair", "clothes")
# How far a part goes into the paper beside it, and is blended in around it, in millimetres.
PAPER, BAND = 8, 12
# From the paper behind a head to where a part may begin, and to where it is all there.
EDGE = 3, 6


def disc(mm):
    size = 2 * round(mm * MM) + 1
    return cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (size, size))


def away(from_here):
    """How far each pixel is from the nearest of these, in millimetres on the face."""
    return cv2.distanceTransform((~from_here).astype(np.uint8), cv2.DIST_L2, 5) / MM


def stubble(hairs):
    """Where a fifth or more of what one sees is hairs."""
    size = round(14 * MM)
    return cv2.boxFilter(hairs.astype(np.float32), -1, (size, size)) > 0.2


def blur(image, sigma):
    if sigma < 8:
        return cv2.GaussianBlur(image, (0, 0), sigma)
    # So wide a blur is the same at a quarter of the size, and ten times as fast.
    small = cv2.resize(image, None, fx=0.25, fy=0.25, interpolation=cv2.INTER_AREA)
    return cv2.resize(cv2.GaussianBlur(small, (0, 0), sigma / 4), image.shape[1::-1], interpolation=cv2.INTER_LINEAR)


def backdrop(picture):
    """The paper behind a head: what has its tone and is one with the upper corner."""
    tone = blur(picture.astype(np.float32), 2)
    like = np.abs(tone - np.median(tone[: len(tone) // 2, :60], axis=(0, 1))).max(2) < 10
    _, pieces = cv2.connectedComponents(like.astype(np.uint8))
    return pieces == pieces[0, 0]


class Shot:
    """What each pixel of one of our renders shows."""

    def __init__(self, shots, n):
        blue, green, red = cv2.split(cv2.imread(str(shots / "parts" / f"{n}.png")).astype(np.float32) / 255)
        number = np.round(red * 32)
        # On an edge the four samples of a pixel show different parts: take what is beside it.
        pure = np.abs(red * 32 - number) < 0.07
        self.kind = self.nearest(number - 1, pure)
        self.edge = ~pure
        skin = pure & (self.kind == 1)
        self.bearded = n < 4
        # Distance from the middle and height, on the face's quarter of the atlas. Hair and
        # eyes have those of the skin beside them.
        self.x = np.abs(self.nearest(green, skin) - 0.5)
        self.y = self.nearest(blue, skin)
        # The average of two other parts can be the number of an eye, at the nape as well.
        self.eye = (self.kind == 2) & self.near((0.07, 0.63), (0.12, 0.08))
        self.eye &= cv2.morphologyEx(self.eye.astype(np.uint8), cv2.MORPH_OPEN, np.ones((3, 3), np.uint8)) > 0

    @staticmethod
    def nearest(values, known):
        _, labels = cv2.distanceTransformWithLabels(
            (~known).astype(np.uint8), cv2.DIST_L2, 5, labelType=cv2.DIST_LABEL_PIXEL
        )
        table = np.zeros(labels.max() + 1, np.float32)
        table[labels[known]] = values[known]
        return table[labels]

    def near(self, center, radius):
        return np.hypot((self.x - center[0]) / radius[0], (self.y - center[1]) / radius[1]) < 1

    def loose(self, photograph):
        """The photograph's own strands where ours shows skin: narrow, dark and tall."""
        grey = blur(cv2.cvtColor(photograph, cv2.COLOR_BGR2GRAY).astype(np.float32), 1)
        dark = cv2.morphologyEx(grey, cv2.MORPH_BLACKHAT, np.ones((1, round(9 * MM)), np.uint8)) > 0.12 * grey + 4
        dark &= (self.kind == 1) & (away(np.isin(self.kind, (4, 5))) < 14) & (away(self.kind == 2) > 4)
        _, pieces, stats, _ = cv2.connectedComponentsWithStats(dark.astype(np.uint8))
        tall = stats[:, cv2.CC_STAT_HEIGHT] > 14 * MM
        return away(dark & tall[pieces]) < 2.5

    @staticmethod
    def pieces(part, around):
        """Of a part that strands cut up, the pieces around these pixels."""
        _, pieces = cv2.connectedComponents(part.astype(np.uint8))
        return part & np.isin(pieces, np.unique(pieces[part & around]))

    def masks(self, photograph):
        """The parts, as 0 and 1. The places on the atlas are those of ../footage/grow.py.

        A collar or a hairline is never quite where the photograph has it. So a border runs
        through skin where it can, some way from both."""
        jaw = np.interp(self.x, [0, 0.1, 0.2, 0.28, 0.5], [0.3, 0.32, 0.4, 0.45, 0.45])
        # The hair in front of a face is a part of it, that at the outline of a head is not.
        near = away(np.isin(self.kind, (1, 2))) < 2
        head = np.isin(self.kind, (1, 2, 4, 5, 6)) & (self.y > jaw) & near
        brows = self.near((0.08, 0.668), (0.08, 0.03))
        # A border through our brow leaves its shade above a photograph's lower one, which is longer too.
        brows |= (away(brows) < 9) & (self.y > 0.66) & (self.x < 0.19)
        strands = np.isin(self.kind, (4, 5)) & ~brows
        if self.bearded:
            strands &= ~((self.y < 0.56) & (self.x < 0.24))
        growth = (cv2.morphologyEx(strands.astype(np.uint8), cv2.MORPH_OPEN, disc(0.7)) > 0) | stubble(strands)
        ears = (self.kind == 1) & self.near((0.314, 0.605), (0.062, 0.105))
        # A beard is dark, narrow and tall too, and he has no strands beside his face.
        skin = head & ~growth & (self.bearded | ~self.loose(photograph))
        eyes = skin & (self.eye | self.near((0.07, 0.63), (0.062, 0.036)) | brows)
        # Below the nostrils and above a beard.
        middle = np.interp(self.x, [0, 0.05, 0.1, 0.2, 0.24], [0.505, 0.505, 0.525, 0.57, 0.59])
        lips = skin & self.near((0, 0.465), (0.1, 0.048)) & (self.y < middle)
        nose = skin & ~eyes & ~ears & (self.x < 0.24) & (self.y < 0.625) & (self.y >= middle)
        # The lamp is on the left: the shadow of a strand falls to its right.
        right = np.ones((1, round(14 * MM)), np.uint8)
        shaded = cv2.dilate(growth.astype(np.uint8), right, anchor=(right.shape[1] - 1, 0)) > 0
        forehead = head & (self.y > 0.68) & (self.x < 0.2)
        # Most single hairs on a cheek are narrower than a pixel, and so are only edges.
        whiskers = (self.edge | np.isin(self.kind, (4, 5))) & (self.x > 0.12)
        temple = whiskers & ~brows & (self.x > 0.15)
        gaze = away(eyes & (self.y < 0.69)) < 2
        neck = (self.kind == 3) | ((self.kind == 1) & (self.y <= jaw))
        cloth = self.kind >= 8
        return {
            "ears": ears,
            "hair": growth | (((away(growth | shaded) < 10) | forehead) & ~(gaze & (away(strands) > 2.5))),
            "eyes": self.pieces(eyes & (away(temple) > 6), self.eye),
            "nose": self.pieces(nose & (away(growth) > 2) & (away(whiskers) > 4), self.x < 0.1),
            "mouth": self.pieces(lips, self.x < 0.05),
            "neck": neck & (away(cloth) > 14),
            "clothes": cloth | (neck & (away(cloth) < 20)),
            # Not round the ear to the nape.
            "face": self.pieces(
                skin & ~ears & (self.x < 0.3) & (away(growth) > 7) & (away(strands) > 1.5), self.eye
            ),
        }


def way(picture, other, where, whole=None):
    """How to move, turn and scale the other picture to where this one shows the same part. A part
    keeps the size and turn that the whole face has, or our eyes would not be of our face."""
    start = np.eye(2, 3, dtype=np.float32) if whole is None else whole
    around = (away(where) < 12).astype(np.uint8)
    x, y, w, h = cv2.boundingRect(around)
    crop = np.s_[y : y + h, x : x + w]
    corner, middle = np.array([x, y], np.float32), np.array([x + w / 2, y + h / 2], np.float32)
    half = lambda image: cv2.resize(image, None, fx=0.5, fy=0.5, interpolation=cv2.INTER_AREA)
    grey = lambda image: blur(half(cv2.cvtColor(image, cv2.COLOR_BGR2GRAY).astype(np.float32)[crop]), 1.2)
    # Within the crop, and at half the size.
    found = start.copy()
    found[:, 2] = (start @ [*corner, 1] - corner) / 2
    kind = cv2.MOTION_AFFINE if whole is None else cv2.MOTION_TRANSLATION
    stop = (cv2.TERM_CRITERIA_EPS | cv2.TERM_CRITERIA_COUNT, 60, 1e-4)
    if whole is not None:
        # That search only knows places: give it the other picture turned and scaled already.
        other, found = warped(other, start), np.eye(2, 3, dtype=np.float32)
    try:
        _, found = cv2.findTransformECC(grey(picture), grey(other), found, kind, stop, half(around[crop]), 5)
    except cv2.error:
        return start
    found[:, 2] = 2 * found[:, 2] + corner - found[:, :2] @ corner
    if whole is not None:
        shift = found[:, 2] if np.linalg.norm(found[:, 2]) < 8 * MM else 0 * middle
        return np.c_[whole[:, :2], whole[:, 2] + whole[:, :2] @ shift].astype(np.float32)
    # What is stretched or slanted is no longer the face to be judged.
    one, size, two = np.linalg.svd(found[:, :2])
    turn = size.mean() * one @ two
    there = found @ [*middle, 1]
    if abs(size.mean() - 1) > 0.15 or np.linalg.norm(there - middle) > 15 * MM:
        return start
    return np.c_[turn, there - turn @ middle].astype(np.float32)


def warped(image, found, how=cv2.INTER_CUBIC):
    size = image.shape[1::-1]
    return cv2.warpAffine(image, found, size, flags=how | cv2.WARP_INVERSE_MAP, borderMode=cv2.BORDER_REPLICATE)


def clean(photograph, ours, kind):
    """Give the photograph the broad tones of our skin and our paper: the painter follows our
    light for some steps, and then goes its own way by some levels."""
    a, b = ours.astype(np.float32), photograph.astype(np.float32)
    # Where both show skin, and not one a brow or a beard. Hair and shirt keep their colour.
    apart = np.log((blur(a, 3) + 6) / (blur(b, 3) + 6))
    bare = away((kind < 1) | (kind >= 7) | stubble(np.isin(kind, (4, 5)))) > 6
    share = bare * np.exp(-((np.ptp(apart, axis=2) / 0.5) ** 2) - (apart.mean(2) / 0.5) ** 2)
    wide = 25 * MM
    gain = blur(apart * share[..., None], wide) / (blur(share, wide)[..., None] + 1e-4)
    red = blur(b, 2)
    colourful = np.clip(((red[..., 2] - red[..., 0]) / (red[..., 2] + 6) - 0.14) / 0.12, 0, 1)
    b *= np.exp(gain * (colourful * np.clip(1 - away(kind >= 0) / 4, 0, 1))[..., None])
    outside = away(kind >= 0)
    apart = a - b
    paper = (outside > 2) & (np.abs(apart).max(2) < 40)
    share = paper.astype(np.float32)[..., None]
    wide = 10 * MM
    shift = blur(apart * share, wide) + 0.02 * np.median(apart[paper], axis=0)
    shift /= blur(share[..., 0], wide)[..., None] + 0.02
    # Not well inside the figure, where its tones are its own.
    share = np.clip((9 - away(kind < 0)) / 6, 0, 1)
    return np.clip(b + shift * share[..., None], 0, 255).astype(np.uint8)


def again(picture):
    """A photograph cannot be taken again. So it is turned and enlarged a little."""
    size = picture.shape[1::-1]
    way = cv2.getRotationMatrix2D((size[0] / 2, size[1] / 2), 1.5, 1.015)
    return cv2.warpAffine(picture, way, size, flags=cv2.INTER_CUBIC, borderMode=cv2.BORDER_REPLICATE)


def beside(picture, other, eye):
    """The other picture with its far side, up to behind this eye, moved to where the picture's ends: row by
    row, and hardly another way in one than in the next, so that an eye stays an eye. Heads look left."""
    rows, cols = np.mgrid[: eye.shape[0], : eye.shape[1]].astype(np.float32)
    apart = np.argmax(~backdrop(other), 1) - np.argmax(~backdrop(picture), 1)
    # Lashes and the hairs of a brow stand out of both.
    reach = round(5 * MM)
    apart = np.median(np.lib.stride_tricks.sliding_window_view(np.pad(apart, reach, mode="edge"), 2 * reach + 1), 1)
    apart = blur(np.repeat(apart.astype(np.float32)[:, None], 64, 1), 4 * MM)[:, :1]
    share = np.clip(1 - (cols - float(np.nonzero(eye.any(0))[0].max())) / (24 * MM), 0, 1)
    return [cv2.remap(image, cols + apart * share * share * (3 - 2 * share), rows, how) for image, how in ((other, cv2.INTER_CUBIC), (eye, cv2.INTER_NEAREST))]


def swapped(picture, other, where, kind, whole=None, marks=None, eyes=None, guide=None, outline=False):
    """The picture with the other's part in it, moved as the guide's would be, or as its own, and with
    its own outline or inside both. An ear has too little in common with another for way(): marks are
    its top and its lobe in our render, and then in the photograph with our ear."""
    if marks:
        here, there = np.array(marks[2:], np.float32), np.array(marks[:2], np.float32)
        found, _ = cv2.estimateAffinePartial2D(here, there)
        where = where & (np.hypot(*(np.mgrid[: where.shape[0], : where.shape[1]] - there.mean(0)[::-1, None, None])) < 45 * MM)
        # They can be too far apart for a mask that stays where our ear was.
        where = warped((away(where) < 1.5).astype(np.uint8), found, cv2.INTER_NEAREST) > 0
        kind = warped(kind, found, cv2.INTER_NEAREST)
    else:
        found = way(picture, other if guide is None else guide, where, whole)
    other = warped(other, found)
    border = np.maximum(away(where), away(~where))
    inside = lambda near, far: np.clip((away(backdrop(picture) | backdrop(other)) - near) / (far - near), 0, 1)
    within = np.ones_like(border) if outline else inside(*EDGE)
    if eyes is not None:
        eyes = warped(eyes.astype(np.uint8), found, cv2.INTER_NEAREST)
        # Half of one eye on half of another is none. Where an outline cuts one of a part that has
        # the eyes, make the two meet.
        _, balls = cv2.connectedComponents(eyes)
        cut = (eyes > 0) & np.isin(balls, np.unique(balls[(eyes > 0) & (within < 1) & (away(where) < BAND)]))
        if cut.any() and where[eyes > 0].mean() > 0.5:
            other, moved = beside(picture, other, cut.astype(np.uint8))
            near = np.clip((16 - away(moved > 0)) / 6, 0, 1)
            within = inside(*EDGE) * (1 - near) + inside(0.3, 1.2) * near
            eyes = np.where(cut, 0, eyes) | moved
            # The eye that this one covers can be larger, and look out from behind the nose.
            where = where | (near == 1)
            border = np.maximum(away(where), away(~where))
    a, b = picture.astype(np.float32), other.astype(np.float32)
    # The colour of the picture just inside the border, fading out across the part. Two pictures never
    # lie exactly on each other: stay away from where one thing ends and another begins.
    matter = np.select([kind < 0, np.isin(kind, (4, 5, 7)), kind >= 8], [0, 1, 2], 3).astype(np.uint8)
    ends = away(cv2.morphologyEx(matter, cv2.MORPH_GRADIENT, np.ones((3, 3), np.uint8)) > 0)
    ring = where & (border < 7) & (ends > 3)
    if ring.any():
        ring = ring.astype(np.float32)
        apart = np.log((blur(a, 3) + 6) / (blur(b, 3) + 6))
        gain = np.broadcast_to(np.median(apart[ring > 0], axis=0), apart.shape)
        for wide in (15 * MM, 6 * MM):
            # Another light makes all three brighter or darker, and not by much. Elsewhere the
            # one shows a shirt or a brow and the other skin, and that is not the light.
            more = apart - gain
            share = ring * np.exp(-((np.ptp(more, axis=2) / 0.15) ** 2) - (more.mean(2) / 0.35) ** 2)
            gain = gain + blur(more * share[..., None], wide) / (blur(share, wide)[..., None] + 0.02)
        # Cloth is no skin, and the photograph has our broad tones: far away it needs no help.
        reach = np.exp(-((border / 20) ** 2)) * np.clip((away(kind >= 8) - 8) / 10, 0, 1)
        b *= np.exp(np.clip(gain, -0.7, 0.7) * reach[..., None])
    # Lines that cross the border meet there, and where the part begins behind an outline: bend
    # it, and only there.
    grey = lambda image: cv2.cvtColor(np.clip(image, 0, 255).astype(np.uint8), cv2.COLOR_BGR2GRAY)
    flow = cv2.DISOpticalFlow_create(cv2.DISOPTICAL_FLOW_PRESET_MEDIUM).calc(grey(blur(a, 2)), grey(blur(b, 2)), None)
    flow *= np.minimum(1, 3 * MM / np.maximum(np.linalg.norm(flow, axis=2), 1e-3))[..., None]
    flow = blur(flow, 4 * MM) * np.exp(-((np.minimum(border, away(within < 0.5)) / 6) ** 2))[..., None]
    if eyes is not None:
        # An iris and the lamp in it are round, and stay so.
        flow *= np.clip((away(eyes > 0) - 1) / 4, 0, 1)[..., None]
    rows, cols = np.mgrid[: a.shape[0], : a.shape[1]].astype(np.float32)
    b = cv2.remap(b, cols + flow[..., 0], rows + flow[..., 1], cv2.INTER_CUBIC, borderMode=cv2.BORDER_REPLICATE)
    b = a + (b - a) * within[..., None]
    # Broad things mix over a wide band, fine ones over a narrow one.
    levels = 4
    sums, masks = [a, b], [blur(where.astype(np.float32), 1.5)]
    stacks = [[], []]
    for _ in range(levels):
        masks.append(cv2.pyrDown(masks[-1]))
        for i in (0, 1):
            small = cv2.pyrDown(sums[i])
            stacks[i].append(sums[i] - cv2.pyrUp(small, dstsize=sums[i].shape[1::-1]))
            sums[i] = small
    mix = lambda one, two, mask: one + mask[..., None] * (two - one)
    out = mix(*sums, masks[-1])
    for one, two, mask in zip(stacks[0][::-1], stacks[1][::-1], masks[-2::-1]):
        out = cv2.pyrUp(out, dstsize=one.shape[1::-1]) + mix(one, two, mask)
    # The broadest of them would reach over half the head.
    out = a + (out - a) * (np.clip((BAND - away(where)) / 6, 0, 1) * within)[..., None]
    return np.clip(np.rint(out), 0, 255).astype(np.uint8)


def leaks(apart, where):
    """How much a picture has changed further from a part than that is blended in, in levels.
    Crumbs of a mask are no part: they lie where nobody looks, and bring pieces of our outline."""
    _, pieces, stats, _ = cv2.connectedComponentsWithStats(where.astype(np.uint8))
    large = stats[:, cv2.CC_STAT_AREA] > 30 * MM * MM
    large[0] = False
    return int(apart[away(large[pieces]) > PAPER + BAND].max(initial=0))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("shots", type=Path)
    parser.add_argument("set", choices=("held", "free"))
    parser.add_argument("--into", choices=("ours", "photograph"), default="ours")
    parser.add_argument("--base", type=Path, help="the mixed/into-<set> of an earlier round, whose untouched photographs to use again")
    parser.add_argument("--place", type=Path, help="for a photograph: the shots of another state of our render, to lay each part where that one's goes")
    parser.add_argument("--look", type=Path, help="also lay all of them side by side, for us")
    args = parser.parse_args()
    turned = args.into == "photograph"
    # Hair and clothes give our render away by themselves, whatever else is in it. So in a
    # photograph they stay photographed.
    parts = [name for name in PARTS if not (turned and name in ("hair", "clothes"))]
    out = args.shots / "mixed" / (f"into-{args.set}" if turned else args.set)
    out.mkdir(parents=True, exist_ok=True)
    marks = json.loads((args.shots / args.set / "ears.json").read_text()) if turned else {}
    rows = []
    for n in sorted(int(path.stem) for path in (args.shots / args.set).glob("[0-9].png")):
        read = lambda folder: cv2.imread(str(args.shots / folder / f"{n}.png"))
        ours, photograph = read("ours"), read(args.set)
        shot = Shot(args.shots, n)
        # Our skin has other tones after a change, and so would a photograph matched to it.
        photograph = cv2.imread(str(args.base / f"{n}-untouched.png")) if args.base else clean(photograph, ours, shot.kind)
        masks = shot.masks(photograph)
        # A part of a photograph has an outline of its own against the paper.
        paper = shot.kind < 0
        grown = {name: mask | (paper & (away(mask) < (12 if name == "hair" else PAPER))) for name, mask in masks.items()}
        picture, other, second = (photograph, ours, again(photograph)) if turned else (ours, photograph, read("again"))
        # A lip of another colour moves a whole jaw by a pixel, and then two pictures differ in
        # more than the lip.
        guide = cv2.imread(str(args.place / "ours" / f"{n}.png")) if args.place else other
        # The hair, the neck and the clothes are no part of the face, and have a size of their own.
        whole = dict.fromkeys(("eyes", "nose", "mouth", "face"), way(picture, guide, masks["face"]))
        seam = parts[n % len(parts)]
        pictures = {
            "untouched": picture,
            "seam": swapped(picture, second, grown[seam], shot.kind, outline=seam in OWN),
            **{
                name: swapped(picture, other, grown[name], shot.kind, whole.get(name), eyes=shot.eye, guide=guide, outline=name in OWN)
                for name in parts
            },
        }
        if turned:
            pictures["ears"] = picture
            for ear in marks[str(n)]:
                pictures["ears"] = swapped(pictures["ears"], ours, grown["ears"], shot.kind, marks=ear)
        else:
            pictures["other"] = photograph
        for name in set(parts) - set(OWN):
            apart = cv2.absdiff(pictures[name], pictures["untouched"]).max(2)
            assert not apart[backdrop(pictures["untouched"])].any(), f"{n}-{name} has changed behind the head"
            leak = 0 if name in ("ears", "neck") else leaks(apart, masks[name])
            assert leak < 3, f"{n}-{name} differs from the picture by {leak} levels far from the part"
        for name, picture in pictures.items():
            cv2.imwrite(str(out / f"{n}-{name}.png"), picture)
        rows.append(np.hstack([cv2.resize(one, None, fx=0.25, fy=0.25, interpolation=cv2.INTER_AREA) for one in pictures.values()]))
        print(n, {name: round(float(masks[name].mean()), 3) for name in parts}, flush=True)
    if args.look:
        cv2.imwrite(str(args.look), np.vstack(rows))
