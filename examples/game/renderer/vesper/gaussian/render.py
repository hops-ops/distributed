# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["mlx==0.32.5", "numpy==2.2.6", "opencv-python-headless==4.12.0.88", "imageio==2.37.0", "imageio-ffmpeg==0.6.0"]
# ///
"""Draw a fitted actor in any pose, from any side.

    uv run vesper/gaussian/render.py <model.glb> <shoot> <actor.npz> <out.png|out.mp4|out.ply> [options]

    --frame NAME        the camera of a frame of the shoot, default the first
    --turn A,B,...      degrees around the actor instead, one picture each, side by side
    --spin N            a video of N frames once around
    --clip NAME --time S  a pose from the model's own animation
    --play FPS          a video of the clip from --time to --until, at FPS
    --bind triangle|skin  move each Gaussian with its triangle, stretch included,
                        or with the blended joints alone
    --light             even light off, one key light from the left on
"""

import argparse
import json
import sys
from pathlib import Path

import cv2
import imageio.v2 as imageio
import mlx.core as mx
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
import splat
from rig import Rig
from views import load

GROUND = 128 / 255


class Actor:
    def __init__(self, model: Path, shoot: Path, fitted: Path):
        self.rig = Rig(model, json.loads((shoot / "shoot.json").read_text())["parts"])
        self.fit = {k: v for k, v in np.load(fitted).items()}
        self.corners = self.rig.face[self.fit["face"]]
        turn = np.array(splat.basis(mx.array(self.fit["turn"])))
        self.axes = turn * np.exp(self.fit["scale"])[:, None]
        self.solid = 1 / (1 + np.exp(-self.fit["solid"]))

    def frame(self, vertices):
        """Two edges and the unit normal of each Gaussian's triangle."""
        a, b, c = (vertices[self.corners[:, i]].astype(np.float64) for i in range(3))
        n = np.cross(b - a, c - a)
        n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-20)
        return np.stack([b - a, c - a, n], axis=2)

    def pose(self, clip=None, time=0.0, bind="triangle"):
        """World centres, axes and surface normals."""
        rig, at = self.rig, self.fit["at"].astype(np.float64)
        joints = rig.pose(clip, time)
        blend = (joints[rig.joint] * rig.weight[..., None, None]).sum(1)
        mixed = (blend[self.corners] * at[..., None, None]).sum(1)[:, :3, :3]
        posed = rig.skin(joints)
        if bind == "triangle":
            rest = self.frame(rig.position)
            # Slivers have no usable frame of their own: the joints move them.
            sound = np.linalg.cond(rest * [[[100, 100, 1]]]) < 1e4
            move = np.where(sound[:, None, None], self.frame(posed) @ np.linalg.inv(np.where(sound[:, None, None], rest, np.eye(3))), mixed)
        else:
            move = mixed
        anchor = (posed[self.corners] * at[..., None]).sum(1)
        center = anchor + np.einsum("nij,nj->ni", move, self.fit["shift"])
        normal = (rig.normal[self.corners] * at[..., None]).sum(1)
        normal = np.einsum("nij,nj->ni", mixed, normal)
        normal /= np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1e-9)
        self.stretch = np.linalg.svd(move, compute_uv=False)
        return center, move @ self.axes, normal

    def draw(self, pose, world, focal, size, light=False, ground=GROUND):
        center, axes, normal = pose
        color = np.clip(self.fit["color"], 0, 1)
        if light:
            eye = -world[:3, :3].T @ world[:3, 3]
            normal = normal * np.sign(((eye - center) * normal).sum(1, keepdims=True) + 1e-9)
            key = world[:3, :3].T @ np.array([-0.62, 0.48, 0.62])
            rim = world[:3, :3].T @ np.array([0.8, 0.35, -0.5])
            lit = lambda d, c: np.clip(normal @ (d / np.linalg.norm(d)), 0, 1)[:, None] * np.array(c)
            shade = np.array([0.16, 0.19, 0.24]) + lit(key, [1.25, 1.12, 0.95]) + lit(rim, [0.25, 0.38, 0.55])
            color = np.clip(color**2.2 * shade, 0, 1) ** (1 / 2.2)
        put = lambda a: mx.array(np.asarray(a, np.float32))
        drawn = np.array(splat.render(put(center), put(axes), put(self.solid), put(color), put(world), focal, size))
        return (np.clip(drawn[..., :3] + (1 - drawn[..., 3:]) * ground, 0, 1) * 255).round().astype(np.uint8)


def export(fit, path):
    """The rest pose as a splat file other viewers open. They hold Y down, so it is turned over."""
    order = np.argsort(-fit["solid"])
    center = (fit["anchor"] + fit["shift"])[order] * [1, -1, -1]
    w, x, y, z = (fit["turn"][order] / np.linalg.norm(fit["turn"][order], axis=1, keepdims=True)).T
    columns = [
        *center.T, *np.zeros((3, len(order))), *((np.clip(fit["color"][order], 0, 1) - 0.5) / 0.28209479177387814).T,
        fit["solid"][order], *fit["scale"][order].T, -x, w, -z, y,
    ]  # fmt: skip
    names = "x y z nx ny nz f_dc_0 f_dc_1 f_dc_2 opacity scale_0 scale_1 scale_2 rot_0 rot_1 rot_2 rot_3".split()
    head = "".join(f"property float {n}\n" for n in names)
    header = f"ply\nformat binary_little_endian 1.0\nelement vertex {len(order)}\n{head}end_header\n"
    path.write_bytes(header.encode() + np.stack(columns, 1).astype("<f4").tobytes())


def around(view, center, degrees):
    """The camera of a shoot's frame turned about the actor's vertical axis."""
    a = np.radians(degrees)
    turn = np.array([[np.cos(a), 0, np.sin(a)], [0, 1, 0], [-np.sin(a), 0, np.cos(a)]])
    out = view.world.copy()
    out[:3, :3] = view.world[:3, :3] @ turn.T
    out[:3, 3] = view.world[:3, :3] @ (center - turn.T @ center) + view.world[:3, 3]
    return out


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for name in ("model", "shoot", "fitted", "out"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--frame")
    parser.add_argument("--turn")
    parser.add_argument("--spin", type=int)
    parser.add_argument("--clip")
    parser.add_argument("--time", type=float, default=0)
    parser.add_argument("--until", type=float)
    parser.add_argument("--play", type=float)
    parser.add_argument("--bind", default="triangle", choices=["triangle", "skin"])
    parser.add_argument("--light", action="store_true")
    parser.add_argument("--scale", type=float, default=1)
    args = parser.parse_args()
    mx.set_cache_limit(2 << 30)
    actor = Actor(args.model, args.shoot, args.fitted)
    views = load(args.shoot)
    view = views[args.frame] if args.frame else next(iter(views.values()))
    center = np.array(json.loads((args.shoot / "shoot.json").read_text())["center"])
    size = tuple(int(s * args.scale) // splat.TILE * splat.TILE for s in view.size)
    focal = view.focal * size[1] / view.size[1]
    ground = 0.12 if args.light else GROUND
    shot = lambda pose, turn: actor.draw(pose, around(view, center, turn), focal, size, args.light, ground)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    if args.out.suffix == ".ply":
        export(actor.fit, args.out)
    elif args.spin or args.play:
        with imageio.get_writer(args.out, fps=args.play or 24, quality=8, macro_block_size=16) as video:
            if args.play:
                turn = float(args.turn or 0)
                for t in np.arange(args.time, args.until, 1 / args.play):
                    video.append_data(shot(actor.pose(args.clip, t, args.bind), turn))
            else:
                pose = actor.pose(args.clip, args.time, args.bind)
                for i in range(args.spin):
                    video.append_data(shot(pose, 360 * i / args.spin))
    else:
        pose = actor.pose(args.clip, args.time, args.bind)
        turns = [float(t) for t in args.turn.split(",")] if args.turn else [0]
        cv2.imwrite(str(args.out), np.hstack([shot(pose, t) for t in turns])[..., ::-1])
        print(f"largest stretch of a Gaussian: median {np.median(actor.stretch[:, 0]):.2f}, 99th percentile {np.percentile(actor.stretch[:, 0], 99):.2f}")
