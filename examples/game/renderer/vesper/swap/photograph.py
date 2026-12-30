# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["mflux==0.25.0", "numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Paint a whole photograph over each picture of the part swap.

    uv run vesper/swap/photograph.py <shots> <held|free> [n ...]

<shots> is what shoot.sh wrote. The photographs land beside it, in held/ or free/, and
photographs.json there says how each was made. Those that are there already stay.

held follows the depth of our mesh, so its shape is ours: against it a part of ours shows
what is wrong with its surface. free sees the depth for one step, enough to stand in the
same place, and has a shape of its own.

Words do not place a light: told of one, the painter lights a face flatly from the front.
So the first steps also follow the broad tones of our picture, wider than 17 mm: its light, and nothing of
its skin or hair.
"""

import argparse
import json
import sys
import time
from pathlib import Path

import cv2
import mlx.core as mx
import numpy as np

HERE = Path(__file__).parent
sys.path.insert(0, str(HERE.parent))

import paint as painter

TURNS = [0, 30, 60, 90]
# How much of the depth each follows, and for how many of the steps.
SETS = {"held": (0.8, 5), "free": (0.6, 1)}
STEPS = 8
# For how many it follows the light.
LEAD = 3
# A lamp that is named is painted too, into the backdrop.
LIGHT = (
    "The left half of the face is softly and warmly lit, the right half falls off into soft, deep shadow. "
    "Nobody and nothing else is in the picture, and the backdrop is empty and evenly dark."
)


def side(turn):
    return painter.side(turn, 0) + (", looking towards the left edge of the picture" if turn else "")


def seen(shots, n):
    """The depth of the figure as the ControlNet reads it, near is white, and its inside."""
    figure = cv2.imread(str(shots / "parts" / f"{n}.png"))[..., 2] > 6
    high, low = (cv2.imread(str(shots / "depth" / f"{n}.png"))[..., c].astype(np.float32) for c in (2, 1))
    # On an edge the two halves of a number are of different places.
    far = cv2.medianBlur(high + low / 255, 5)
    near, back = np.percentile(far[figure], [0.1, 99.9])
    grey = 40 + 215 * np.clip((back - far) / (back - near), 0, 1)
    # The painter's outline is not quite ours. Its last tones are ours only well inside, or
    # what ours has there and its picture has not would shine on the paper.
    inside = cv2.erode(figure.astype(np.float32), np.ones((71, 71), np.uint8))
    return cv2.merge([np.where(figure, grey, 0).astype(np.uint8)] * 3), cv2.GaussianBlur(inside, (0, 0), 8)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("shots", type=Path)
    parser.add_argument("set", choices=SETS)
    parser.add_argument("n", type=int, nargs="*", default=range(8))
    parser.add_argument("--seed", type=int, default=11)
    args = parser.parse_args()
    strength, until = SETS[args.set]
    out = args.shots / args.set
    out.mkdir(exist_ok=True)
    mx.set_cache_limit(2 << 30)
    weights = painter.snapshot_download(painter.WEIGHTS)
    record_path = out / "photographs.json"
    done = json.loads(record_path.read_text())["photographs"] if record_path.exists() else {}
    model = None
    for n in args.n:
        path = out / f"{n}.png"
        if path.exists():
            continue
        start = time.time()
        depth, inside = seen(args.shots, n)
        ours = cv2.cvtColor(cv2.imread(str(args.shots / "ours" / f"{n}.png")), cv2.COLOR_BGR2RGB)
        prompt = (HERE / f"{'kael' if n < 4 else 'lyra'}.txt").read_text().strip()
        prompt = prompt.replace("{view}", side(TURNS[n % 4])).replace("{light}", LIGHT)
        if model is None:
            model = painter.ZImageTurboControlnet(
                model_config=painter.ConfigResolution.resolve(weights, painter.BASE), model_path=weights
            )
        image = painter.generate(
            model,
            prompt,
            depth,
            ours,
            np.zeros_like(inside),
            np.ones_like(inside),
            args.seed + n,
            STEPS,
            strength,
            until,
            LEAD,
            inside,
        )
        cv2.imwrite(str(path), cv2.cvtColor(image[..., :3], cv2.COLOR_RGB2BGR))
        done[str(n)] = {"prompt": prompt, "seed": args.seed + n, "seconds": round(time.time() - start)}
        print(f"{args.set} {n}: {time.time() - start:.0f} s, peak {mx.get_peak_memory() / 2**30:.0f} GB", flush=True)
        record = {
            "generator": painter.WEIGHTS,
            "revision": Path(weights).name,
            "base": painter.BASE,
            "license": painter.LICENSE,
            "tool": "mflux 0.25.0",
            "steps": STEPS,
            "strength": strength,
            "until": until,
            "lead": LEAD,
            "photographs": done,
        }
        record_path.write_text(json.dumps(record, indent="\t") + "\n")
