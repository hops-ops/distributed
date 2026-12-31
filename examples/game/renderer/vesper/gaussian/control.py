# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["mlx==0.32.5", "numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Is a fit better than the plain texture at the held-out views, or only softer?

    uv run vesper/gaussian/control.py <shoots> <footage> <fit> [out.json]

Two pictures that disagree in detail score better against each other once one
is blurred. So the texture baseline fit.py drew is scored again after a slight
blur, beside how sharp each picture is: the root mean square of its Laplacian
over the actor, times 1000.
"""

import json
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from fit import matte, score
from views import load


def sharpness(image, body):
    grey = cv2.cvtColor(image, cv2.COLOR_RGB2GRAY)
    inside = cv2.erode(body.astype(np.uint8), np.ones((9, 9), np.uint8)) > 0
    return float(np.sqrt((cv2.Laplacian(grey, cv2.CV_32F) ** 2)[inside].mean()) * 1000)


if __name__ == "__main__":
    shoots, footage, fit = map(Path, sys.argv[1:4])
    entries = [e["view"].split("/") for e in json.loads((footage / "actor.json").read_text())["views"] if e["held_out"]]
    known = {shoot: load(shoots / shoot) for shoot in {s for s, _ in entries}}
    read = lambda path: cv2.imread(str(path))[..., ::-1].astype(np.float32) / 255
    rows = {}
    for shoot, name in entries:
        truth = cv2.imread(str(footage / shoot / f"{name}.png"), cv2.IMREAD_UNCHANGED)
        body = matte(known[shoot][name], truth)[0] > 0.5
        wanted = truth[..., 2::-1].astype(np.float32) / 255
        texture = read(fit / f"{shoot}_{name}.texture.png")
        pictures = {
            "photograph": wanted,
            "gaussians": read(fit / f"{shoot}_{name}.png"),
            "texture": texture,
            "texture blurred 1 px": cv2.GaussianBlur(texture, (0, 0), 1),
            "texture blurred 1.5 px": cv2.GaussianBlur(texture, (0, 0), 1.5),
            "texture blurred 2 px": cv2.GaussianBlur(texture, (0, 0), 2),
        }
        for label, picture in pictures.items():
            scores = {} if label == "photograph" else score(picture, wanted, body)
            rows.setdefault(label, []).append([scores.get("psnr", np.nan), scores.get("ssim", np.nan), sharpness(picture, body)])
    result = {}
    for label, row in rows.items():
        psnr, ssim, sharp = np.mean(row, axis=0)
        result[label] = {"sharpness": round(float(sharp), 1)}
        if label != "photograph":
            result[label] |= {"psnr": round(float(psnr), 2), "ssim": round(float(ssim), 3)}
        print(label, result[label])
    if len(sys.argv) > 4:
        Path(sys.argv[4]).write_text(json.dumps(result, indent="\t") + "\n")
