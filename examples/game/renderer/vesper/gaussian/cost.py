# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["mlx==0.32.5", "numpy==2.2.6", "opencv-python-headless==4.12.0.88", "imageio==2.37.0", "imageio-ffmpeg==0.6.0"]
# ///
"""What drawing a fitted actor as quads asks of a GPU, at the sizes a game shows it.

    uv run vesper/gaussian/cost.py <model.glb> <shoot> <actor.npz> [out.json]

Counts the quads that survive and the pixels they shade, the way browser splat
viewers draw them: a rectangle out to sqrt(8) standard deviations. It counts
work. It does not time a browser.
"""

import json
import sys
from pathlib import Path

import mlx.core as mx
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
import splat
from render import Actor
from views import load

REACH = 8**0.5

if __name__ == "__main__":
    model, shoot, fitted = map(Path, sys.argv[1:4])
    actor = Actor(model, shoot, fitted)
    view = next(iter(load(shoot).values()))
    put = lambda a: mx.array(np.asarray(a, np.float32))
    center, axes, _ = actor.pose("Slash", 0.7)
    seen = actor.solid > 1 / 255
    result = {"gaussians": len(seen), "visible": int(seen.sum()), "sizes": {}}
    for height in (1536, 768, 384, 192):
        scale = height / view.size[1]
        size = tuple(int(s * scale) for s in view.size)
        _, cov, _ = splat.project(put(center), put(axes), put(view.world), view.focal * scale, (size[0] / 2, size[1] / 2))
        xx, xy, yy = np.array(cov, np.float64).T
        middle, spread = (xx + yy) / 2, np.sqrt(((xx - yy) / 2) ** 2 + xy**2)
        long, short = np.sqrt(middle + spread), np.sqrt(np.maximum(middle - spread, 1e-9))
        area = (2 * REACH) ** 2 * long * short * seen
        drawn = splat.render(put(center), put(axes), put(actor.solid), put(actor.fit["color"]), put(view.world), view.focal * scale, tuple(-(-s // splat.TILE) * splat.TILE for s in size))
        covered = int((np.array(drawn[..., 3]) > 0.5).sum())
        result["sizes"][height] = {
            "actor pixels": covered,
            "shaded pixels": int(area.sum()),
            "layers": round(float(area.sum() / covered), 1),
        }
    print(json.dumps(result, indent="\t"))
    if len(sys.argv) > 4:
        Path(sys.argv[4]).write_text(json.dumps(result, indent="\t") + "\n")
