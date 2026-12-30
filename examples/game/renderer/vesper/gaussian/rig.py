"""The skinned meshes of a Vesper model, read straight from its GLB."""

import json
import re
import struct
from pathlib import Path

import numpy as np

TYPES = {5120: np.int8, 5121: np.uint8, 5122: np.int16, 5123: np.uint16, 5125: np.uint32, 5126: np.float32}
WIDTH = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


def matrix(t, r, s):
    x, y, z, w = r
    turn = np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y)],
            [2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x)],
            [2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y)],
        ]
    )
    out = np.eye(4)
    out[:3, :3] = turn * s
    out[:3, 3] = t
    return out


class Rig:
    def __init__(self, path: Path, parts):
        """parts: patterns over mesh names. Triangles carry the 1-based index of the first that matches."""
        data = path.read_bytes()
        length = struct.unpack_from("<I", data, 12)[0]
        self.doc = json.loads(data[20 : 20 + length])
        self.data = data[28 + length :]
        nodes = self.doc["nodes"]
        self.parent = {c: i for i, n in enumerate(nodes) for c in n.get("children", [])}
        skin = self.doc["skins"][0]
        self.joints = skin["joints"]
        self.inverse = self.read(skin["inverseBindMatrices"]).reshape(-1, 4, 4).transpose(0, 2, 1).astype(np.float64)
        columns = {k: [] for k in ("position", "normal", "joint", "weight", "face", "part")}
        base = 0
        for node in nodes:
            part = next((i + 1 for i, p in enumerate(parts) if "mesh" in node and re.search(p, node["name"])), 0)
            if not part:
                continue
            for piece in self.doc["meshes"][node["mesh"]]["primitives"]:
                a = piece["attributes"]
                position = self.read(a["POSITION"])
                weight = self.read(a["WEIGHTS_0"])
                index = self.read(piece["indices"]) if "indices" in piece else np.arange(len(position))
                columns["position"].append(position)
                columns["normal"].append(self.read(a["NORMAL"]))
                columns["joint"].append(self.read(a["JOINTS_0"]).astype(np.int64))
                columns["weight"].append(weight / weight.sum(1, keepdims=True))
                columns["face"].append(index.reshape(-1, 3).astype(np.int64) + base)
                columns["part"].append(np.full(index.size // 3, part))
                base += len(position)
        for key, value in columns.items():
            setattr(self, key, np.concatenate(value))

    def read(self, index):
        accessor = self.doc["accessors"][index]
        assert "sparse" not in accessor
        view = self.doc["bufferViews"][accessor["bufferView"]]
        kind = np.dtype(TYPES[accessor["componentType"]])
        width, count = WIDTH[accessor["type"]], accessor["count"]
        start = view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
        stride = view.get("byteStride", kind.itemsize * width)
        raw = np.lib.stride_tricks.as_strided(
            np.frombuffer(self.data, np.uint8, offset=start), (count, kind.itemsize * width), (stride, 1)
        )
        value = np.ascontiguousarray(raw).view(kind).reshape(count, width) if width > 1 else np.ascontiguousarray(raw).view(kind).reshape(count)
        if accessor.get("normalized"):
            value = value.astype(np.float32) / np.iinfo(kind).max
        return value

    def pose(self, clip=None, time=0.0):
        """One 4x4 per joint, from rest position to posed position."""
        nodes = self.doc["nodes"]
        local = {
            i: [np.array(n.get(k, d), np.float64) for k, d in (("translation", [0, 0, 0]), ("rotation", [0, 0, 0, 1]), ("scale", [1, 1, 1]))]
            for i, n in enumerate(nodes)
        }
        for animation in self.doc["animations"]:
            if animation["name"] != clip:
                continue
            for channel in animation["channels"]:
                slot = {"translation": 0, "rotation": 1, "scale": 2}.get(channel["target"]["path"])
                if slot is None:
                    continue
                sampler = animation["samplers"][channel["sampler"]]
                times, values = self.read(sampler["input"]), self.read(sampler["output"])
                assert sampler.get("interpolation", "LINEAR") in ("LINEAR", "STEP")
                k = int(np.clip(np.searchsorted(times, time) - 1, 0, max(len(times) - 2, 0)))
                a, b = values[k].astype(np.float64), values[min(k + 1, len(values) - 1)].astype(np.float64)
                span = times[min(k + 1, len(times) - 1)] - times[k]
                f = float(np.clip((time - times[k]) / span, 0, 1)) if span > 0 else 0.0
                if slot == 1:
                    b = -b if a @ b < 0 else b
                value = a + (b - a) * f
                local[channel["target"]["node"]][slot] = value / np.linalg.norm(value) if slot == 1 else value
        world = {}

        def place(i):
            if i not in world:
                here = matrix(*local[i])
                world[i] = place(self.parent[i]) @ here if i in self.parent else here
            return world[i]

        return np.stack([place(j) @ self.inverse[n] for n, j in enumerate(self.joints)])

    def skin(self, joints):
        """Posed vertex positions."""
        blend = (joints[self.joint] * self.weight[..., None, None]).sum(1)
        return np.einsum("nij,nj->ni", blend[:, :3, :3], self.position) + blend[:, :3, 3]
