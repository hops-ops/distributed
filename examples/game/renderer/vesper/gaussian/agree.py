# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""How far painted views disagree about the same point of the actor.

    uv run vesper/gaussian/agree.py <shoots> <footage> [<out.json>]

Compares what each view painted itself with what the other views painted at
the same surface points, both seen within about 70 degrees of square on. Tone
is the difference left after blurring away anything finer than 1 cm. A low
detail figure with a good tone means the views agree on colour and invent
their own strands or threads.
"""

import json
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from views import Take, gather, load

NAMES = {"skin": (1, 5), "hair": (4,), "jacket": (6, 7, 8), "vest": (9,), "jeans": (10,)}

if __name__ == "__main__":
    shoots, footage = Path(sys.argv[1]), Path(sys.argv[2])
    entries = json.loads((footage / "actor.json").read_text())["views"]
    known = {name: load(shoots / name) for name in {e["view"].split("/")[0] for e in entries}}
    takes = []
    for e in entries:
        shoot, name = e["view"].split("/")
        if not e["held_out"]:
            takes.append(Take(known[shoot][name], cv2.imread(str(footage / shoot / f"{name}.png"), cv2.IMREAD_UNCHANGED)))
    totals = {k: np.zeros(4) for k in NAMES}
    for i, take in enumerate(takes):
        view, image = take.view, take.image
        # Every second pixel is plenty, and views from the far side see nothing in common.
        part = slice(None, None, 2), slice(None, None, 2)
        seen = np.isfinite(view.z)
        pitch = np.median(view.z[seen]) / view.focal
        near = [t for j, t in enumerate(takes) if j != i and abs((t.view.turn - view.turn + 180) % 360 - 180) <= 100]
        other, sight, _ = gather(view.position[part], view.normal[part], near, pitch)
        both = (seen & (image[..., 3] == 255) & (view.facing > 0.35) & ~view.pointed)[part] & (sight > 0.35)
        mine = image[part][..., :3].astype(np.float32)
        wide = 0.004 / pitch / 2
        for label, parts in NAMES.items():
            use = both & np.isin(view.part[part], parts)
            use = cv2.erode(use.astype(np.uint8), np.ones((5, 5), np.uint8)) > 0
            if use.sum() < 2000:
                continue
            share = np.maximum(cv2.GaussianBlur(use.astype(np.float32), (0, 0), wide), 1e-3)[..., None]
            soft = lambda a: cv2.GaussianBlur(a * use[..., None], (0, 0), wide) / share
            a, b = soft(mine), soft(other)
            square = lambda d: float((d[use] ** 2).sum())
            totals[label] += [use.sum() * 3, square(mine - other), square(a - b), square((mine - a) - (other - b))]
    result = {}
    for label, (count, full, tone, detail) in totals.items():
        if count:
            psnr = lambda e: round(float(10 * np.log10(255**2 * count / max(e, 1e-9))), 1)
            result[label] = {"pixels": int(count / 3), "psnr": psnr(full), "tone_psnr": psnr(tone), "detail_psnr": psnr(detail)}
            print(label, result[label])
    if len(sys.argv) > 3:
        Path(sys.argv[3]).write_text(json.dumps(result, indent="\t") + "\n")
