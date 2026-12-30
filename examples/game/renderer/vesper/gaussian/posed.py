# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["mlx==0.32.5", "numpy==2.2.6", "scipy==1.16.0", "opencv-python-headless==4.12.0.88"]
# ///
"""The plain texture baseline of fit.py, in a pose.

    uv run vesper/gaussian/posed.py <model.glb> <shoots> <footage> <shoot>/<frame> <out.png>

<shoot> is one that holds an instant of a clip, such as actor-strike. Every
pixel of its depth pass is traced back to the point of the skin it shows, and
takes the footage's best colour of that point at rest. No Gaussians, no fit.
"""

import json
import sys
from pathlib import Path

import cv2
import numpy as np
from scipy.spatial import cKDTree

sys.path.insert(0, str(Path(__file__).parent.parent))
sys.path.insert(0, str(Path(__file__).parent))
from bake import fill
from fit import look
from rig import Rig
from views import GROUPS, Take, load

CLIP, TIME = "Slash", 0.7  # of actor-strike in ../capture.mjs
STEP = 0.0008  # metres between the points a pixel is matched to

if __name__ == "__main__":
    model, shoots, footage = map(Path, sys.argv[1:4])
    shoot, name = sys.argv[4].split("/")
    view = load(shoots / shoot)[name]
    known, takes = {}, []
    for entry in json.loads((footage / "actor.json").read_text())["views"]:
        if not entry["held_out"]:
            s, n = entry["view"].split("/")
            known[s] = known.get(s) or load(shoots / s)
            takes.append(Take(known[s][n], cv2.imread(str(footage / s / f"{n}.png"), cv2.IMREAD_UNCHANGED)))
    rig = Rig(model, json.loads((shoots / shoot / "shoot.json").read_text())["parts"])
    posed = rig.skin(rig.pose(CLIP, TIME))
    rng = np.random.default_rng(0)
    picture = np.full((*view.part.shape, 3), 128, np.float32)
    seen = np.zeros(view.part.shape, np.float32)
    for part in np.unique(view.part[view.part > 0]):
        here = view.part == part
        faces = rig.face[rig.part == part]
        a, b, c = (posed[faces[:, i]] for i in range(3))
        area = np.linalg.norm(np.cross(b - a, c - a), axis=1) / 2
        pick = rng.choice(len(faces), int(area.sum() / STEP**2) + 1, p=area / area.sum())
        at = rng.dirichlet([1, 1, 1], len(pick))[..., None]
        near, which = cKDTree((posed[faces[pick]] * at).sum(1)).query(view.position[here])
        point = (rig.position[faces[pick[which]]] * at[which]).sum(1)
        normal = (rig.normal[faces[pick[which]]] * at[which]).sum(1)
        color, sight, _ = look(point, normal, takes)
        picture[here], seen[here] = color, sight
        print(f"part {part}: {here.sum()} pixels, matched within {np.median(near) * 1000:.2f} mm, {(sight > 0).mean():.0%} photographed")
    for group in GROUPS:
        here = np.isin(view.part, group)
        photographed = (here & (seen > 0)).astype(np.float32)
        if photographed.any():
            picture[here] = fill(picture, photographed)[here]
    cv2.imwrite(sys.argv[5], picture.round().clip(0, 255).astype(np.uint8))
