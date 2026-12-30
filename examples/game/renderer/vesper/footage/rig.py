"""Triangles of a Vesper model at rest, read straight from its GLB."""

import json
import re
import struct

import numpy as np

TYPES = {5120: np.int8, 5121: np.uint8, 5122: np.int16, 5123: np.uint16, 5125: np.uint32, 5126: np.float32}
WIDTH = {"SCALAR": 1, "VEC2": 2, "VEC3": 3}


def triangles(path, names):
    """Corners in metres and their places on the atlas, for every mesh whose name matches."""
    data = path.read_bytes()
    length = struct.unpack_from("<I", data, 12)[0]
    doc, data = json.loads(data[20 : 20 + length]), data[28 + length :]

    def read(index):
        accessor = doc["accessors"][index]
        assert "sparse" not in accessor
        view = doc["bufferViews"][accessor["bufferView"]]
        kind, shape = np.dtype(TYPES[accessor["componentType"]]), (accessor["count"], WIDTH[accessor["type"]])
        row = kind.itemsize * shape[1]
        start = view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
        raw = np.lib.stride_tricks.as_strided(
            np.frombuffer(data, np.uint8, offset=start), (shape[0], row), (view.get("byteStride", row), 1)
        )
        value = np.ascontiguousarray(raw).view(kind).reshape(shape)
        return value.astype(np.float32) / np.iinfo(kind).max if accessor.get("normalized") else value

    corners, places = [], []
    for node in doc["nodes"]:
        if "mesh" not in node or not re.search(names, node["name"]):
            continue
        for piece in doc["meshes"][node["mesh"]]["primitives"]:
            face = read(piece["indices"]).reshape(-1, 3).astype(np.int64)
            corners.append(read(piece["attributes"]["POSITION"])[face])
            places.append(read(piece["attributes"]["TEXCOORD_0"])[face])
    return np.concatenate(corners), np.concatenate(places)
