# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "scipy==1.15.3"]
# ///
"""Take the movements of a face out of GNM v4.

    uv run vesper/expressions.py <gnm>

Writes expressions.json, the names, and expressions.bin, how far each of them moves each
vertex of the GNM body. generate.mjs makes the shape keys of the models from both, so nobody
needs GNM itself for that.

GNM has 68 named movements (gnm_openxr_head.npz), and they are sculpted on the head alone. The
head and the body are one mesh there, with its vertices in another order. So each movement goes
over vertex by vertex, as it is. The studio wrote them in the 383 shapes that the two models
share first, which takes up to 9 mm off a pair of funneled lips.

<gnm> holds gnm_body.npz, gnm_head.npz and gnm_openxr_head.npz of GNM v4:
huggingface.co/google/gnm-v4, Apache License 2.0.
"""

import argparse
import hashlib
import json
from pathlib import Path

import numpy as np
from scipy.spatial import cKDTree

HERE = Path(__file__).parent
SOURCE = "8d61589a34a9d2edbaf29a36bf280421f3aab632"
SHA256 = {
    "body": "262c7a3ff1a3b28926b3b251324a58c465eace7a8d1950c9da28f41db3556353",
    "head": "89bfb586614cf9baf7afbbe552877d6e96ea9d1877117fb8d01ebca0b0a2fc44",
    "openxr_head": "92b12b276fa9612c529ff58ff68847691ba31ec3551f498f8f7e32a5dc544229",
}
# What a face here can do: one movement of GNM, or several at once where no uneven face needs
# them apart. README.md says what each is for.
MOVES = {
    "jaw_drop": "jaw_drop",
    "lips_toward": "lips_toward",
    "lip_pucker": "lip_pucker_l lip_pucker_r",
    "lip_funneler": "lip_funneler_lb lip_funneler_lt lip_funneler_rb lip_funneler_rt",
    "lip_stretcher": "lip_stretcher_l lip_stretcher_r",
    "lip_pressor": "lip_pressor_l lip_pressor_r",
    "lower_lip_suck": "lip_suck_lb lip_suck_rb",
    "lower_lip_depressor": "lower_lip_depressor_l lower_lip_depressor_r",
    "upper_lip_raiser_l": "upper_lip_raiser_l",
    "upper_lip_raiser_r": "upper_lip_raiser_r",
    "lip_corner_puller_l": "lip_corner_puller_l",
    "lip_corner_puller_r": "lip_corner_puller_r",
    "lip_corner_depressor": "lip_corner_depressor_l lip_corner_depressor_r",
    "chin_raiser": "chin_raiser_b chin_raiser_t",
    "tongue_up": "tongue_up",
    "tongue_out": "tongue_out",
    "cheek_raiser": "cheek_raiser_l cheek_raiser_r",
    "nose_wrinkler": "nose_wrinkler_l nose_wrinkler_r",
    "eyes_closed": "eyes_closed_l eyes_closed_r",
    "lid_tightener": "lid_tightener_l lid_tightener_r",
    "upper_lid_raiser": "upper_lid_raiser_l upper_lid_raiser_r",
    "brow_lowerer": "brow_lowerer_l brow_lowerer_r",
    "inner_brow_raiser": "inner_brow_raiser_l inner_brow_raiser_r",
    "outer_brow_raiser_l": "outer_brow_raiser_l",
    "outer_brow_raiser_r": "outer_brow_raiser_r",
}
# Steps of the table in metres: 4 micrometres, and up to 12 cm.
STEP = 2.0**-18


def load(folder, key):
    path = folder / f"gnm_{key}.npz"
    found = hashlib.sha256(path.read_bytes()).hexdigest()
    if found != SHA256[key]:
        raise SystemExit(f"{path} is not the file of GNM {SOURCE}: its SHA-256 is {found}")
    return np.load(path, allow_pickle=False)


def body_vertices(body, head):
    """Which vertex of the body each one of the head is."""
    there, here = body["template_vertex_positions"], head["template_vertex_positions"]
    # The body stands on the ground and the head does not. Teeth are the same in both.
    teeth = [m["vertex_groups"][list(m["vertex_group_names"]).index("teeth")] > 0.5 for m in (body, head)]
    far, near = cKDTree(there).query(here + there[teeth[0]].mean(0) - here[teeth[1]].mean(0))
    found = np.where(far < 1e-5, near, -1)
    print(f"{(found < 0).sum()} of {len(found)} vertices are at another place in the body")
    # That is the neck, which is as wide as the body needs it. From a triangle whose neighbour
    # is known, two corners are, and they say which one it is in the body.
    corners = {(a, b): c for t in body["triangles"].tolist() for a, b, c in (t, t[1:] + t[:1], t[2:] + t[:2])}
    while (found < 0).any():
        for t in head["triangles"].tolist():
            for a, b, c in (t, t[1:] + t[:1], t[2:] + t[:2]):
                if found[c] < 0 <= min(found[a], found[b]):
                    found[c] = corners[found[a], found[b]]
    if not np.array_equal(body["expression_basis"][:, found], head["expression_basis"]):
        raise SystemExit("the head and the body are not one mesh")
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("gnm", type=Path)
    folder = parser.parse_args().gnm
    body, head, named = (load(folder, key) for key in SHA256)
    if not np.array_equal(named["template_vertex_positions"], head["template_vertex_positions"]):
        raise SystemExit("the named movements are of another head")
    found = body_vertices(body, head)
    names = list(named["expression_names"])
    rows, moves = [], []
    for name, parts in MOVES.items():
        delta = sum(named["expression_basis"][names.index(part)] for part in parts.split())
        steps = np.rint(delta / STEP).astype(int)
        which = np.flatnonzero(np.abs(steps).max(1) > 1)
        which = which[np.argsort(found[which])]
        rows.append(np.column_stack([found[which], steps[which]]))
        moves.append({"name": name, "vertices": len(which)})
        print(f"{name:22}{len(which):6} vertices, {1000 * np.linalg.norm(delta, axis=1).max():5.1f} mm")
    rows = np.vstack(rows)
    if np.abs(rows[:, 1:]).max() > 32767:
        raise SystemExit("a movement is too long for the table")
    (HERE / "expressions.bin").write_bytes(rows.astype("<i8").astype("<u2").tobytes())
    (HERE / "expressions.json").write_text(json.dumps({"source": SOURCE, "step": STEP, "moves": moves}, indent="\t") + "\n")
    print(f"{rows.nbytes // 4} bytes")


if __name__ == "__main__":
    main()
