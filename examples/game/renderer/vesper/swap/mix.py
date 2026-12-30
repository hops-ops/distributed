# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Put parts of a photograph into our render, one at a time.

    uv run vesper/swap/mix.py <shots> <held|free> [--look <sheet.jpg>]

<shots> is what shoot.sh and photograph.py wrote. Writes mixed/<set>/<n>-<condition>.png:

 1 our render, untouched        6 neck
 2 ears                         7 clothing
 3 hair and forehead            8 the whole face
 4 eyes, lids and brows         9 a part of another render of ours: only the seam is new
 5 nose, cheeks and mouth      10 the whole photograph

A part is moved to where ours is, bent a little at its border, given our colour along the
border and blended in over several scales. What a judge finds in 2 to 8 and not in 1 should
be the part, and 9 says whether it is the seam.
"""

import argparse
from pathlib import Path

import cv2
import numpy as np

# Pixels to a millimetre of a face in the creator, at 1536 pixels.
MM = 1536 / (24 * (0.98 * 1.82 / 1.8 * 1.898 / 0.085))
PARTS = {2: "ears", 3: "hair", 4: "eyes", 5: "middle", 6: "neck", 7: "clothes", 8: "face"}


def disc(mm):
    size = 2 * round(mm * MM) + 1
    return cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (size, size))


def away(from_here):
    """How far each pixel is from the nearest of these, in millimetres on the face."""
    return cv2.distanceTransform((~from_here).astype(np.uint8), cv2.DIST_L2, 5) / MM


def blur(image, sigma):
    if sigma < 8:
        return cv2.GaussianBlur(image, (0, 0), sigma)
    # So wide a blur is the same at a quarter of the size, and ten times as fast.
    small = cv2.resize(image, None, fx=0.25, fy=0.25, interpolation=cv2.INTER_AREA)
    return cv2.resize(cv2.GaussianBlur(small, (0, 0), sigma / 4), image.shape[1::-1], interpolation=cv2.INTER_LINEAR)


class Shot:
    """What each pixel of one of our renders shows."""

    def __init__(self, shots, n):
        blue, green, red = cv2.split(cv2.imread(str(shots / "parts" / f"{n}.png")).astype(np.float32) / 255)
        number = np.round(red * 32)
        # On an edge the four samples of a pixel show different parts: take what is beside it.
        pure = np.abs(red * 32 - number) < 0.07
        self.kind = self.nearest(number - 1, pure)
        skin = pure & (self.kind == 1)
        self.bearded = n < 4
        # Distance from the middle and height, on the face's quarter of the atlas. Hair and
        # eyes have those of the skin beside them.
        self.x = np.abs(self.nearest(green, skin) - 0.5)
        self.y = self.nearest(blue, skin)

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
        brows = self.near((0.08, 0.668), (0.075, 0.024))
        # A border through our brow leaves its shade above a photograph's lower one.
        brows |= (away(brows) < 9) & (self.y > 0.668) & (self.x < 0.155)
        strands = np.isin(self.kind, (4, 5))
        if self.bearded:
            strands &= ~((self.y < 0.56) & (self.x < 0.24))
        growth = cv2.morphologyEx(strands.astype(np.uint8), cv2.MORPH_OPEN, disc(0.7)) > 0
        ears = np.isin(self.kind, (1,)) & self.near((0.302, 0.605), (0.075, 0.12))
        # A beard is dark, narrow and tall too, and he has no strands beside his face.
        skin = head & ~growth & (self.bearded | ~self.loose(photograph))
        eyes = skin & ((self.kind == 2) | self.near((0.07, 0.63), (0.062, 0.036)) | brows)
        middle = skin & ~eyes & ~ears & (self.y < 0.625) & (self.x < 0.24) & (self.y > 0.38)
        # The lamp is on the left: the shadow of a strand falls to its right.
        right = np.ones((1, round(14 * MM)), np.uint8)
        shaded = cv2.dilate(growth.astype(np.uint8), right, anchor=(right.shape[1] - 1, 0)) > 0
        forehead = head & (self.y > 0.68) & (self.x < 0.2)
        gaze = away(eyes & (self.y < 0.69)) < 2
        neck = (self.kind == 3) | ((self.kind == 1) & (self.y <= jaw))
        cloth = self.kind >= 8
        return {
            "ears": ears,
            "hair": growth | (((away(growth | shaded) < 10) | forehead) & ~(gaze & (away(strands) > 2.5))),
            "eyes": self.pieces(eyes, self.kind == 2),
            "middle": self.pieces(middle & (away(growth) > 2), self.x < 0.1),
            "neck": neck & (away(cloth) > 14),
            "clothes": cloth | (neck & (away(cloth) < 20)),
            "face": self.pieces(skin & ~ears & (away(growth) > 5), self.kind == 2),
        }


def moved(ours, other, where):
    """The other picture moved, turned and scaled to where ours shows the same part."""
    around = (away(where) < 12).astype(np.uint8)
    x, y, w, h = cv2.boundingRect(around)
    crop = np.s_[y : y + h, x : x + w]
    half = lambda image: cv2.resize(image, None, fx=0.5, fy=0.5, interpolation=cv2.INTER_AREA)
    grey = lambda image: blur(half(cv2.cvtColor(image, cv2.COLOR_BGR2GRAY).astype(np.float32)[crop]), 1.2)
    still = np.eye(2, 3, dtype=np.float32)
    stop = (cv2.TERM_CRITERIA_EPS | cv2.TERM_CRITERIA_COUNT, 60, 1e-4)
    try:
        _, way = cv2.findTransformECC(grey(ours), grey(other), still.copy(), cv2.MOTION_AFFINE, stop, half(around[crop]), 5)
    except cv2.error:
        way = still.copy()
    way[:, 2] *= 2
    size = np.linalg.svd(way[:, :2], compute_uv=False)
    middle = np.array([w / 2, h / 2, 1])
    far = np.linalg.norm(way @ middle - middle[:2])
    if size.min() < 0.9 or size.max() > 1.1 or far > 15 * MM:
        way = still
    corner = np.array([x, y], np.float32)
    way[:, 2] += corner - way[:, :2] @ corner
    return cv2.warpAffine(
        other, way, other.shape[1::-1], flags=cv2.INTER_CUBIC | cv2.WARP_INVERSE_MAP, borderMode=cv2.BORDER_REPLICATE
    )


def clean(photograph, ours, kind):
    """Give the photograph our paper: the painter's comes out some levels lighter or darker."""
    outside = away(kind >= 0)
    apart = ours.astype(np.float32) - photograph
    paper = (outside > 2) & (np.abs(apart).max(2) < 40)
    share = paper.astype(np.float32)[..., None]
    wide = 10 * MM
    shift = blur(apart * share, wide) + 0.02 * np.median(apart[paper], axis=0)
    shift /= blur(share[..., 0], wide)[..., None] + 0.02
    # Not well inside the figure, where its tones are its own.
    share = np.clip((9 - away(kind < 0)) / 6, 0, 1)
    return np.clip(photograph + shift * share[..., None], 0, 255).astype(np.uint8)


def swapped(ours, other, where, kind):
    """Our picture with the other's part in it."""
    other = moved(ours, other, where)
    a, b = ours.astype(np.float32), other.astype(np.float32)
    border = np.maximum(away(where), away(~where))
    # The colour of ours just inside the border, fading out across the part. Two pictures never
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
            # other shows a shirt or a brow and ours skin, and that says nothing about the light.
            more = apart - gain
            share = ring * np.exp(-((np.ptp(more, axis=2) / 0.15) ** 2) - (more.mean(2) / 0.35) ** 2)
            gain = gain + blur(more * share[..., None], wide) / (blur(share, wide)[..., None] + 0.02)
        # Cloth is no skin, and the photograph has our broad tones: far away it needs no help.
        reach = np.exp(-((border / 20) ** 2)) * np.clip((away(kind >= 8) - 8) / 10, 0, 1)
        b *= np.exp(np.clip(gain, -0.7, 0.7) * reach[..., None])
    # Lines that cross the border meet there: bend the part, and only there.
    grey = lambda image: cv2.cvtColor(np.clip(image, 0, 255).astype(np.uint8), cv2.COLOR_BGR2GRAY)
    flow = cv2.DISOpticalFlow_create(cv2.DISOPTICAL_FLOW_PRESET_MEDIUM).calc(grey(blur(a, 2)), grey(blur(b, 2)), None)
    flow *= np.minimum(1, 3 * MM / np.maximum(np.linalg.norm(flow, axis=2), 1e-3))[..., None]
    flow = blur(flow, 4 * MM) * np.exp(-((border / 6) ** 2))[..., None]
    rows, cols = np.mgrid[: a.shape[0], : a.shape[1]].astype(np.float32)
    b = cv2.remap(b, cols + flow[..., 0], rows + flow[..., 1], cv2.INTER_CUBIC, borderMode=cv2.BORDER_REPLICATE)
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
    return np.clip(out, 0, 255).astype(np.uint8)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("shots", type=Path)
    parser.add_argument("set", choices=("held", "free"))
    parser.add_argument("--look", type=Path, help="also lay all of them side by side, for us")
    args = parser.parse_args()
    out = args.shots / "mixed" / args.set
    out.mkdir(parents=True, exist_ok=True)
    rows = []
    for n in range(8):
        read = lambda folder: cv2.imread(str(args.shots / folder / f"{n}.png"))
        ours, again, photograph = read("ours"), read("again"), read(args.set)
        shot = Shot(args.shots, n)
        photograph = clean(photograph, ours, shot.kind)
        masks = shot.masks(photograph)
        # A part of a photograph has an outline of its own against the paper.
        paper = shot.kind < 0
        for name, share in (("hair", 12), ("clothes", 8), ("ears", 4), ("neck", 4), ("face", 4)):
            masks[name] = masks[name] | (paper & (away(masks[name]) < share))
        pictures = {1: ours, 10: photograph}
        for number, name in PARTS.items():
            pictures[number] = swapped(ours, photograph, masks[name], shot.kind)
        pictures[9] = swapped(ours, again, masks[list(PARTS.values())[n % 7]], shot.kind)
        for number, picture in pictures.items():
            cv2.imwrite(str(out / f"{n}-{number}.png"), picture)
        rows.append(np.hstack([cv2.resize(pictures[i], None, fx=0.25, fy=0.25, interpolation=cv2.INTER_AREA) for i in range(1, 11)]))
        print(n, {name: round(float(mask.mean()), 3) for name, mask in masks.items()}, flush=True)
    if args.look:
        cv2.imwrite(str(args.look), np.vstack(rows))
