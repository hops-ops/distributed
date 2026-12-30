# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Lay pictures out side by side with captions.

    uv run vesper/gaussian/sheet.py <out.jpg> <tile height> <row> [<row> ...]

A row is a comma-separated list of caption=picture[@x0:y0:x1:y1], where the
box is a crop in pixels of the picture.
"""

import sys
from pathlib import Path

import cv2
import numpy as np

out, tall, rows = Path(sys.argv[1]), int(sys.argv[2]), []
for row in sys.argv[3:]:
    tiles = []
    for item in row.split(","):
        caption, source = item.split("=", 1)
        path, _, box = source.partition("@")
        image = cv2.imread(path, cv2.IMREAD_COLOR)
        assert image is not None, path
        if box:
            x0, y0, x1, y1 = map(int, box.split(":"))
            image = image[y0:y1, x0:x1]
        scale = tall / image.shape[0]
        image = cv2.resize(image, None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA if scale < 1 else cv2.INTER_CUBIC)
        bar = np.full((36, image.shape[1], 3), 24, np.uint8)
        cv2.putText(bar, caption, (10, 25), cv2.FONT_HERSHEY_SIMPLEX, 0.62, (235, 235, 235), 1, cv2.LINE_AA)
        tiles.append(np.vstack([bar, image]))
    rows.append(np.hstack(tiles))
wide = max(r.shape[1] for r in rows)
sheet = np.vstack([np.pad(r, ((0, 0), (0, wide - r.shape[1]), (0, 0)), constant_values=24) for r in rows])
out.parent.mkdir(parents=True, exist_ok=True)
cv2.imwrite(str(out), sheet, [cv2.IMWRITE_JPEG_QUALITY, 92])
