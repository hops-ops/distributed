"""Views of a capture shoot: passes, cameras and carrying colour between them.

Every surface of a dressed actor has to agree between views, and only the skin
and the jacket's shell have an atlas. The depth pass has none of those limits:
it places each pixel in space, so any painted view can be looked up from any
other, hair and trim included.
"""

import json
from dataclasses import dataclass
from functools import cached_property
from pathlib import Path

import cv2
import numpy as np

HAIR = 4
BEARD = 5
# Parts that may lend each other colour: the head's skin with what grows on or
# sits in it, the hair, the jacket with its trim, the vest and the jeans.
GROUPS = ((1, 2, 3, 5), (4,), (6, 7, 8), (9,), (10,))
# The trunk ends and the raised arms begin this far from the middle, in metres.
ARM = 0.25


@dataclass
class View:
    shoot: Path
    name: str
    turn: float
    elevation: float
    world: np.ndarray  # world to camera, 4x4
    focal: float  # pixels
    size: tuple  # width, height
    near: float  # distance that depth 1 stands for
    far: float

    @property
    def key(self):
        return f"{self.shoot.name}/{self.name}"

    @property
    def eye(self):
        return -self.world[:3, :3].T @ self.world[:3, 3]

    @cached_property
    def raw(self):
        image = cv2.imread(str(self.shoot / f"{self.name}.depth.png"), cv2.IMREAD_UNCHANGED)
        assert image is not None and image.dtype == np.uint16, self.key
        return image

    @cached_property
    def part(self):
        # OpenCV reads RGBA as BGRA: the part id is in blue.
        return cv2.imread(str(self.shoot / f"{self.name}.atlas.png"), cv2.IMREAD_UNCHANGED)[..., 0].astype(np.uint8)

    @cached_property
    def z(self):
        """Distance along the view axis in metres. Infinite outside the mesh and where depth is clipped."""
        z = self.far - self.raw / 65535.0 * (self.far - self.near)
        return np.where((self.part > 0) & (self.raw > 0) & (self.raw < 65535), z, np.inf).astype(np.float32)

    @cached_property
    def normal(self):
        """World normal towards the camera, per pixel."""
        image = cv2.imread(str(self.shoot / f"{self.name}.normal.png"), cv2.IMREAD_COLOR)[..., ::-1]
        return (image.astype(np.float32) / 127.5 - 1) @ self.world[:3, :3].astype(np.float32)

    @cached_property
    def position(self):
        """World position per pixel, meaningless where z is infinite."""
        width, height = self.size
        y, x = np.mgrid[:height, :width].astype(np.float32) + 0.5
        z = np.where(np.isfinite(self.z), self.z, 0)
        local = np.dstack([(x - width / 2) * z / self.focal, -(y - height / 2) * z / self.focal, -z])
        return (local - self.world[:3, 3].astype(np.float32)) @ self.world[:3, :3].astype(np.float32)

    @cached_property
    def facing(self):
        towards = self.eye.astype(np.float32) - self.position
        towards /= np.maximum(np.linalg.norm(towards, axis=2, keepdims=True), 1e-6)
        return np.clip((self.normal * towards).sum(2), 0, 1) * (self.part > 0)

    @cached_property
    def pointed(self):
        """Arms that point at the camera. The model paints them hanging down instead."""
        across = abs(self.world[2, 0]) > 0.95
        return across & (np.abs(self.position[..., 0]) > ARM) & np.isfinite(self.z)

    def project(self, points):
        """Pixel coordinates (x, y) and distance of world points."""
        local = points @ self.world[:3, :3].T.astype(np.float32) + self.world[:3, 3].astype(np.float32)
        z = np.maximum(-local[..., 2], 1e-6)
        x = self.size[0] / 2 + self.focal * local[..., 0] / z
        y = self.size[1] / 2 - self.focal * local[..., 1] / z
        return x, y, z


def load(shoot: Path):
    record = json.loads((shoot / "shoot.json").read_text())
    width, height = record["size"]
    reach = record.get("reach", record["wide"])
    return {
        f["name"]: View(
            shoot,
            f["name"],
            f["turn"],
            f["elevation"],
            np.array(f["view"]).reshape(4, 4).T,
            record["projection"][5] * height / 2,
            (width, height),
            record["distance"] - reach,
            record["distance"] + reach,
        )
        for f in record["frames"]
    }


def bare(view, image):
    """Pixels of the mesh where the footage shows the backdrop: the person is slimmer there."""
    grey = np.abs(image[..., :3].astype(np.int16) - 128).max(2) < 10
    outside = view.part == 0
    labels = cv2.connectedComponents((grey | outside).astype(np.uint8), connectivity=4)[1]
    return grey & ~outside & np.isin(labels, np.unique(labels[outside]))


def border(size, margin=96, least=0.1):
    """A body is cut off at the frame's edge and the model smears it there."""
    width, height = size
    rows, cols = np.mgrid[:height, :width]
    return np.clip(
        np.minimum(np.minimum(rows, height - 1 - rows), np.minimum(cols, width - 1 - cols)) / margin, least, 1
    ).astype(np.float32)


@dataclass
class Take:
    """One painted view."""

    view: View
    image: np.ndarray  # BGRA uint8, opaque where this view painted it itself

    @cached_property
    def usable(self):
        """Which of its own pixels may colour the surface, less towards the frame's edge."""
        view = self.view
        square = lambda n: np.ones((n, n), np.uint8)
        fresh = (self.image[..., 3] == 255) & np.isfinite(view.z) & ~view.pointed
        fresh &= cv2.dilate(bare(view, self.image).astype(np.uint8), square(15)) == 0
        # Stay inside each part, and further inside the whole outline: they
        # never match the footage exactly and backdrop would pass for skin.
        inner = np.zeros_like(fresh)
        for group in GROUPS:
            inner |= cv2.erode(np.isin(view.part, group).astype(np.uint8), square(3)) > 0
        inner &= cv2.erode((view.part > 0).astype(np.uint8), square(9)) > 0
        return (fresh & inner).astype(np.float32) * border(view.size)


def carry(target: View, takes):
    """What earlier footage says about each pixel of target.

    Returns colour and how squarely the best view saw each point, 0 where none did.
    """
    seen = np.isfinite(target.z)
    pitch = np.median(target.z[seen]) / target.focal
    color, best, _ = gather(target.position, target.normal, takes, pitch)
    return color * seen[..., None], best * seen


def gather(points, normal, takes, pitch=0.0, tolerance=0.006):
    """The footage of whichever source sees each surface point most squarely.

    points, normal: height x width x 3. pitch: metres between neighbouring
    points, so that a closer view is averaged down to them. Only opaque pixels
    count: they are what a view painted itself, so nothing is resampled twice.
    Returns BGR, facing and the finest pixel, in metres, any source had there.
    """
    color = np.zeros((*points.shape[:2], 3), np.float32)
    best = np.zeros(points.shape[:2], np.float32)
    finest = np.full(points.shape[:2], np.inf, np.float32)
    for take in takes:
        source = take.view
        x, y, z = source.project(points)
        x, y = (x - 0.5).astype(np.float32), (y - 0.5).astype(np.float32)
        towards = source.eye.astype(np.float32) - points
        towards /= np.maximum(np.linalg.norm(towards, axis=2, keepdims=True), 1e-6)
        facing = np.clip((normal * towards).sum(2), 0, 1)
        seen = cv2.remap(take.usable, x, y, cv2.INTER_NEAREST, borderValue=0)
        distance = np.where(np.isfinite(source.z), source.z, 1e3).astype(np.float32)
        there = cv2.remap(distance, x, y, cv2.INTER_NEAREST, borderValue=1e3)
        # A slanted surface changes depth within the pixel it is looked up in.
        pixel = z / source.focal
        visible = (np.abs(there - z) < tolerance + 1.5 * pixel / np.maximum(facing, 0.15)) & (facing > 0.3)
        sight = facing * seen * visible
        finest = np.where(sight > 0, np.minimum(finest, pixel / np.maximum(facing, 0.3)), finest)
        ratio = pitch * source.focal / np.median(source.z[np.isfinite(source.z)])
        picture = take.image[..., :3].astype(np.float32)
        if ratio > 1.3:
            picture = cv2.GaussianBlur(picture, (0, 0), 0.4 * ratio)
        better = sight > best
        color[better] = cv2.remap(picture, x, y, cv2.INTER_LINEAR)[better]
        best = np.maximum(best, sight)
    return color, best, finest
