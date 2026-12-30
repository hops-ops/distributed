# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["mflux==0.25.0", "numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Film a dressed actor through several capture shoots, one view at a time.

    uv run vesper/footage/shoot.py <shoots> <out> <view> ...

<shoots> holds the shoots capture.mjs wrote for one model. A view is
<shoot>/<frame>. The prompt of a shoot is <shoot>.txt beside this file, with a
{view} placeholder and an optional {arms}. Views are painted in the order given and footage lands in
<out>/<shoot>/<frame>.png. Views that already have footage are not painted
again, so a stopped run continues where it was.

This is ../paint.py with one change: earlier views are carried forward through
the depth pass, not through the skin atlas. Hair, beard, trim, shirt and jeans
have no atlas and would otherwise be invented afresh in every view.
"""

import argparse
import json
import sys
import time
from pathlib import Path

import cv2
import mlx.core as mx
import numpy as np

sys.path.insert(0, str(Path(__file__).parent.parent))
sys.path.insert(0, str(Path(__file__).parent))

import paint as painter
from views import HAIR, Take, border, carry, load


def arms(turn):
    """The A-pose in words. From the side the near arm points at the camera."""
    if 70 <= abs((turn + 180) % 360 - 180) <= 110:
        return "his near arm stretched out straight towards the camera with its open hand in front of his hip, his far arm out of sight behind him"
    return "his straight arms held out away from his sides with open hands"


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("shoots", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("views", nargs="+")
    parser.add_argument("--seed", type=int, default=11)
    parser.add_argument("--steps", type=int, default=8)
    parser.add_argument("--strength", type=float, default=0.8)
    parser.add_argument("--until", type=int, default=5)
    parser.add_argument("--lead", type=int, default=4)
    args = parser.parse_args()

    shoots = {}
    for key in args.views:
        shoot = key.split("/")[0]
        shoots.setdefault(shoot, None)
        shoots[shoot] = shoots[shoot] or load(args.shoots / shoot)
    # Freed buffers otherwise pile up until the machine swaps, and every view
    # after the first takes three times as long.
    mx.set_cache_limit(2 << 30)
    weights = painter.snapshot_download(painter.WEIGHTS)
    model = None
    record_path = args.out / "actor.json"
    done = json.loads(record_path.read_text())["views"] if record_path.exists() else []
    takes = []
    for key in args.views:
        shoot, name = key.split("/")
        view = shoots[shoot][name]
        path = args.out / shoot / f"{name}.png"
        path.parent.mkdir(parents=True, exist_ok=True)
        if path.exists():
            takes.append(Take(view, cv2.imread(str(path), cv2.IMREAD_UNCHANGED)))
            continue
        start = time.time()
        body = view.part > 0
        width, height = view.size
        color, earlier = carry(view, takes)
        sight = view.facing * border(view.size)
        # The rules of ../paint.py: keep what an earlier view saw well or about
        # as well as this one does, follow the broad colours of the rest.
        keep = (body & (earlier > 0) & (earlier >= np.minimum(painter.GOOD, 0.85 * sight))).astype(np.uint8)
        for shape in (cv2.MORPH_CLOSE, cv2.MORPH_OPEN):
            keep = cv2.morphologyEx(keep, shape, np.ones((15, 15), np.uint8))
        keep &= body & (earlier > 0)
        # Bare patches between two painted sides follow their surroundings too,
        # but only within one material: denim must not tint a neck.
        # One nobody has seen yet starts from the colours around it, and follows nothing.
        known, follow = painter.fill(color, (body & (earlier > 0)).astype(np.float32)), np.zeros_like(earlier)
        for kind in np.unique(view.material[body]):
            here = view.material == kind
            seen = (here & (earlier > 0)).astype(np.float32)
            if seen.any():
                known[here] = painter.fill(color, seen)[here]
                near = cv2.GaussianBlur(seen, (0, 0), width / 12) / np.maximum(cv2.GaussianBlur(here.astype(np.float32), (0, 0), width / 12), 1e-3)
                follow[here] = np.clip(2.5 * near, 0, 1)[here]
        # The backdrop is held, so the outline has to be the mesh's. Hair may
        # cross it by about 5 mm: a groomed head has no hard edge.
        loose = int(0.005 * view.focal / np.median(view.z[np.isfinite(view.z)]))
        hair = cv2.dilate((view.material == HAIR).astype(np.uint8), np.ones((2 * loose + 1, 2 * loose + 1), np.uint8)) > 0
        backdrop = (cv2.erode((~body).astype(np.uint8), np.ones((9, 9), np.uint8)) > 0) & ~hair
        known[~body] = painter.BACKDROP
        keep = (keep | backdrop).astype(np.float32)
        depth = cv2.merge([(view.raw >> 8).astype(np.uint8)] * 3)
        rgb = cv2.cvtColor(np.clip(known, 0, 255).astype(np.uint8), cv2.COLOR_BGR2RGB)
        template = (Path(__file__).parent / f"{shoot}.txt").read_text().strip()
        prompt = template.replace("{view}", painter.side(view.turn, view.elevation)).replace("{arms}", arms(view.turn))
        if model is None:
            model = painter.ZImageTurboControlnet(
                model_config=painter.ConfigResolution.resolve(weights, painter.BASE), model_path=weights
            )
        image = painter.generate(
            model, prompt, depth, rgb, keep, follow, args.seed, args.steps, args.strength, args.until, args.lead
        )
        image = cv2.cvtColor(image, cv2.COLOR_RGBA2BGRA)
        cv2.imwrite(str(path), image)
        takes.append(Take(view, image))
        done.append(
            {
                "view": key,
                "prompt": prompt,
                "kept": round(float(keep[body].mean()), 4),
                "seconds": round(time.time() - start),
            }
        )
        print(f"{key}: kept {keep[body].mean():.0%}, {time.time() - start:.0f} s, peak {mx.get_peak_memory() / 2**30:.0f} GB", flush=True)
        record = {
            "generator": painter.WEIGHTS,
            "revision": Path(weights).name,
            "base": painter.BASE,
            "license": painter.LICENSE,
            "tool": "mflux 0.25.0",
            **{k: getattr(args, k) for k in ("seed", "steps", "strength", "until", "lead")},
            "views": done,
        }
        record_path.write_text(json.dumps(record, indent="\t") + "\n")
