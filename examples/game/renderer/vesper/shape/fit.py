# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "scipy==1.15.3"]
# ///
"""Give a character the face of some portraits.

    node vesper/generate.mjs <gnm-studio> --rest <rest>
    uv run vesper/shape/fit.py <gnm> <rest> kael

Reads shape/<name>.json. For each picture of the same face it has "size", "points", where the
points of points.json are, in pixels from the corner and, for one that is hidden or has no
corner to aim at, how unsure that is in millimetres, "outline", places on the edge of the
cheeks and the jaw, "profile" and "under", places on the middle of the face and below the
chin seen from the side, and "turned", about how many degrees the head is turned to its
left, if that is much. Writes shape/<name>.bin, which generate.mjs adds to the model, and
puts into the json how it went.

 1. The average person of GNM is placed before each lens, and its 170 head shapes are mixed
    until the points meet. Each is a normal variable among people: the further from 0 it is,
    the more it costs, so the face is one that there could be. Our own head is not in it: the
    studio's sliders hollow a cheek as no shape does, and where there is no mark that would
    stay. A picture does not say how large a head is or where: ours keeps its size and neck.
 2. What is still missing moves the skin around each point, smoothly and to 0 where the head
    ends. One picture says nothing about how far a point is from the lens; the one from
    another side does.
 3. Lips are closed and lids lie on the eyes as they did, no triangle is left turned over, and
    ear lobes are round.

<gnm> holds gnm_body.npz and gnm_head.npz of GNM v4: huggingface.co/google/gnm-v4, Apache
License 2.0. The studio's body has the vertices of the first, in its order.
"""

import argparse
import json
from pathlib import Path

import numpy as np
from scipy.optimize import least_squares
from scipy.sparse import coo_matrix, diags, identity, kron
from scipy.sparse.linalg import splu
from scipy.spatial import cKDTree
from scipy.spatial.transform import Rotation

HERE = Path(__file__).parent
# The creator's portrait lens: 85 mm on film 24 mm high.
LENS = 85 / 24
# How sure a mark is, in millimetres on the face. An outline has no corner to aim at.
MARK, EDGE = 0.7, 1.5
# The kinds of edges, and the direction in which such a place says where the edge is: across
# the picture or down.
EDGES = {"outline": 0, "profile": 0, "under": 1}
# How far from the mark of an ear lobe the skin is made round, in metres.
LOBE = 0.01
# About what a head turns.
PIVOT = np.array([0, 1.6, 0.05])


def group(gnm, name):
    return gnm["vertex_groups"][list(gnm["vertex_group_names"]).index(name)] > 0.5


def ball(positions):
    """The middle and the radius of the sphere that these lie on."""
    middle = positions.mean(0)
    around = positions - middle
    found = np.linalg.lstsq(np.c_[2 * around, np.ones(len(around))], (around**2).sum(1), rcond=None)[0]
    return middle + found[:3], np.sqrt(found[3] + found[:3] @ found[:3])


class Head:
    def __init__(self, body, head, rest):
        self.rest = rest.astype(float)
        self.template = template = body["template_vertex_positions"].astype(float)
        self.eyes = {side: group(body, f"{side}_eye") for side in ("left", "right")}
        self.outside = group(body, "eye_exteriors")
        self.sockets = group(body, "eye_sockets")
        self.side = np.sign(template[:, 0])
        self.joints = [str(name) for name in body["joint_names"]]
        self.triangles = body["triangles"]
        skin = group(body, "skin")
        x, y, z = template.T
        face = group(body, "hockey_mask")
        links = np.sort(np.concatenate([self.triangles[:, [0, 1]], self.triangles[:, [1, 2]], self.triangles[:, [2, 0]]]), 1)
        links = np.unique(links, axis=0)
        # What can be the edge of a face: a cheek or the jaw, or from the side its middle.
        cheek = face & (abs(x) > 0.025)
        middle = skin & (abs(x) < 0.025) & (y > 1.48) & (z > 0.05)
        self.edge = dict.fromkeys(EDGES, links[middle[links].all(1)]) | {"outline": links[cheek[links].all(1)]}

        # Both models have the same head at rest, in another place and order. Only at the neck
        # the one with a body goes on differently.
        other = head["template_vertex_positions"].astype(float)
        shift = template[group(body, "eyes")].mean(0) - other[group(head, "eyes")].mean(0)
        apart, same = cKDTree(template).query(other + shift)
        known = (apart < 1e-5) & (other[:, 1] + shift[1] > 1.47)
        assert len(set(same[known])) == known.sum() > 0.75 * len(known), "not the two models of one release"
        # The throat goes along with the jaw: a neck of its own is not to be seen in a face.
        known &= ~(skin & ~face & (y < 1.53))[same]
        same = same[known]

        # The studio makes a body as tall as it has to be, and GNM's shapes with it.
        scale = np.ptp(self.rest[:, 1]) / np.ptp(template[:, 1])
        count = sum(str(name).startswith("head") for name in head["identity_names"])
        shapes = head["vertex_identity_basis"][:count, known].astype(float) * scale
        # Take out what moves, turns or scales the whole head.
        place = self.rest[same] - PIVOT
        turns = [np.cross(axis, place) for axis in np.eye(3)]
        ways = np.stack([*(np.tile(axis, (len(place), 1)) for axis in np.eye(3)), *turns, place]).reshape(7, -1)
        shapes -= (np.linalg.lstsq(ways.T, shapes.reshape(count, -1).T, rcond=None)[0].T @ ways).reshape(shapes.shape)
        # The way from our head to that of the average person, in the place and size of ours. The
        # studio's sliders make forms that no mix of the shapes has, a hollow in a cheek say.
        average = (scale * template[same] - self.rest[same]).ravel()
        average -= np.linalg.lstsq(ways.T, average, rcond=None)[0] @ ways
        # Below, down to where clothes have been cut to the body, the skin goes from one to
        # the other.
        every = np.zeros((count + 1, *self.rest.shape))
        every[:, same] = np.concatenate([shapes, average.reshape(1, -1, 3)])
        self.skin = np.flatnonzero(skin & (y > 1.40))
        self.held = np.zeros(len(template), bool)
        self.held[same] = True
        self.still = y < 1.42
        self.around, self.bend = self.bending()
        fixed = (self.held | self.still)[self.skin]
        loose = ~fixed
        flat = every[:, self.skin].transpose(1, 0, 2).reshape(len(self.skin), -1)
        solve = splu(self.bend[loose][:, loose].tocsc())
        flat[loose] = solve.solve(-(self.bend[loose][:, fixed] @ flat[fixed]))
        every[:, self.skin] = flat.reshape(len(self.skin), count + 1, 3).transpose(1, 0, 2)
        self.shapes, self.average = every[:-1], every[-1]
        # numpy warns of overflow in products on some Macs where there is none.
        assert np.isfinite(self.shapes).all()
        # The lips lie on each other and the lids on the eyes.
        lips = [np.flatnonzero(group(body, f"{which}_lip")) for which in ("upper", "lower")]
        away, near = cKDTree(self.rest[lips[1]]).query(self.rest[lips[0]])
        self.lips = np.stack([lips[0], lips[1][near]], 1)[(away > 0) & (away < 5e-4)]
        self.lids = {}
        for side, eye in self.eyes.items():
            around = np.flatnonzero(group(body, f"{side}_orbital_region"))
            away, _ = cKDTree(self.rest[eye]).query(self.rest[around])
            self.lids[side] = around[away < 1.2e-3]

    def bending(self):
        """As matrices: the move of the skin around each vertex, and the cost of another one."""
        place = np.full(len(self.rest), -1)
        place[self.skin] = np.arange(len(self.skin))
        faces = place[self.triangles]
        faces = faces[(faces >= 0).all(1)]
        a, b = np.concatenate([faces[:, [0, 1]], faces[:, [1, 2]], faces[:, [2, 0]]]).T
        near = 1 / np.maximum(np.linalg.norm(self.rest[self.skin[a]] - self.rest[self.skin[b]], axis=1), 1e-4)
        links = coo_matrix((np.r_[near, near], (np.r_[a, b], np.r_[b, a])), (len(self.skin),) * 2).tocsr()
        around = diags(1 / np.asarray(links.sum(1)).ravel()) @ links
        away = around - identity(len(self.skin))
        return around, (away.T @ away + 1e-7 * identity(len(self.skin))).tocsr()

    def closed(self, moves):
        """What is missing after such moves for the lips to meet and the lids to lie on the
        eyes as before, in the form of Picture.sight."""
        rows, vertices, ways, wanted = [], [], [], []

        def row(ids, way, missing):
            """The sum of the moves of some vertices, each along its own way."""
            rows.extend([len(wanted)] * len(ids))
            vertices.extend(ids)
            ways.extend(way)
            wanted.append(missing)

        for pair in self.lips:
            for axis in np.eye(3):
                row(pair, [axis, -axis], -axis @ (moves[pair[0]] - moves[pair[1]]))
        for side, eye in self.eyes.items():
            around = np.flatnonzero(self.sockets & (self.side == self.side[eye][0]))
            before, after = (ball(positions[eye & self.outside]) for positions in (self.rest, self.rest + moves))
            for lid in self.lids[side]:
                out = (self.rest + moves)[lid] - after[0]
                gap = np.linalg.norm(self.rest[lid] - before[0]) - before[1]
                out, reach = out / np.linalg.norm(out), np.linalg.norm(out) - after[1]
                row([lid, *around], [out, *np.tile(-out / len(around), (len(around), 1))], gap - reach)
        columns = 3 * np.array(vertices)[:, None] + np.arange(3)
        ways = coo_matrix(
            (np.array(ways).ravel(), (np.repeat(rows, 3), columns.ravel())), (len(wanted), moves.size)
        )
        return ways.tocsc(), np.array(wanted), np.full(len(wanted), 0.05)

    def eased(self, sights, free):
        """Move the skin so that the marks are met and no fold appears."""
        inside = np.repeat(np.isin(np.arange(len(self.rest)), self.skin), 3)
        system = kron(self.bend + diags(1e-7 + 10.0 * self.still[self.skin]), identity(3)).tocsc()
        right = np.zeros(3 * len(self.skin))
        for ways, wanted, unsure in sights:
            ways = ways[:, inside]
            system += free * ways.T @ diags((MARK / unsure) ** 2) @ ways
            right += free * ways.T @ (wanted * (MARK / unsure) ** 2)
        moves = np.zeros_like(self.rest)
        moves[self.skin] = splu(system.tocsc()).solve(right).reshape(-1, 3)
        # What lies in the skin goes along: an eye as one piece, the rest with what is beside it.
        inner = np.setdiff1d(np.flatnonzero(self.held), self.skin)
        away, near = cKDTree(self.rest[self.skin]).query(self.rest[inner], k=12)
        share = 1 / np.maximum(away, 1e-4)
        moves[inner] = (moves[self.skin[near]] * share[..., None]).sum(1) / share.sum(1)[:, None]
        for eye in self.eyes.values():
            moves[eye] = moves[self.sockets & (self.side == self.side[eye][0])].mean(0)
        return moves

    def unfolded(self, moves):
        """Where a triangle of the skin has turned over, its corners go along with the skin around,
        seen from the average person: our own head has folds at the corners of its lips."""
        own = moves - self.average
        faces = self.triangles[np.isin(self.triangles, self.skin).all(1)]
        place = np.full(len(self.rest), -1)
        place[self.skin] = np.arange(len(self.skin))

        def facing(positions):
            a, b, c = positions[faces].transpose(1, 0, 2)
            across = np.cross(b - a, c - a)
            return across / np.linalg.norm(across, axis=1)[:, None]

        before = facing(self.template)
        patch = np.zeros(len(self.rest), bool)
        for turn in range(300):
            turned = (before * facing(self.rest + self.average + own)).sum(1) < 0.2
            if not turned.any():
                return self.average + own
            patch[faces[turned]] = True
            if turn % 30 == 29:
                patch[faces[patch[faces].any(1)]] = True
            own[patch] = (self.around @ own[self.skin])[place[patch]]
        raise AssertionError(f"{turned.sum()} triangles stay turned over")

    def rounded(self, moves, lobes):
        """GNM's ear lobes end in a square corner. Smooth the skin there, and swell it again as
        much, or an ear would shrink: Taubin, A signal processing approach to fair surface design,
        1995."""
        places = (self.rest + moves)[self.skin]
        away = cKDTree((self.rest + moves)[lobes]).query(places)[0]
        share = np.exp(-((away / LOBE) ** 2))[:, None]
        for much in [0.6, -0.61] * 40:
            places += much * share * (self.around @ places - places)
        out = moves.copy()
        out[self.skin] = places - self.rest[self.skin]
        return out

    def joined(self, moves):
        """How far each joint moves: an eye turns about its own middle."""
        joints = np.zeros((len(self.joints), 3))
        for side, eye in self.eyes.items():
            joints[self.joints.index(f"{side}_eye")] = moves[eye].mean(0)
        return joints


class Picture:
    def __init__(self, head, marks, points):
        self.size = marks["size"]
        names = list(marks["points"])
        self.ids = np.array([points[name] for name in names])
        self.at = np.array([marks["points"][name][:2] for name in names], float)
        self.unsure = np.array([(*marks["points"][name], MARK)[2] for name in names])
        self.names = names
        self.outline = np.array([place for kind in EDGES for place in marks.get(kind, [])], float).reshape(-1, 2)
        self.kinds = [kind for kind in EDGES for _ in marks.get(kind, [])]
        self.ways = np.array([EDGES[kind] for kind in self.kinds], int)
        self.turned = np.radians(marks.get("turned", 0))
        self.head = head

    def see(self, view, positions):
        """Pixels, and metres from the lens."""
        seen = Rotation.from_rotvec(view[:3]).apply(positions - PIVOT) + [view[3], view[4], -view[5]]
        away = -seen[:, 2]
        focal = LENS * self.size
        return self.size / 2 + focal * np.stack([seen[:, 0], -seen[:, 1]], 1) / away[:, None], away

    def edges(self, view, positions):
        """Where the face ends at each place on an edge: on the line between which two vertices,
        and how far along it."""
        seen, _ = self.see(view, positions)
        found = []
        for kind, way, place in zip(self.kinds, self.ways, self.outline):
            a, b = self.head.edge[kind].T
            level, start, end = place[1 - way], seen[a, 1 - way], seen[b, 1 - way]
            along = (level - start) / np.where(start == end, np.inf, end - start)
            # An edge below is the lowest there is, one beside the farthest from the middle.
            out = 1 if way else np.sign(place[0] - self.size / 2)
            across = out * (seen[a, way] + along * (seen[b, way] - seen[a, way]))
            here = (along >= 0) & (along <= 1)
            assert here.any(), f"an edge has a place beside no face: {place}"
            most = np.where(here, across, -np.inf).argmax()
            found.append((a[most], b[most], along[most]))
        return np.array(found).reshape(-1, 3)

    def misses(self, view, positions, edges):
        """How far each mark is from its place on the face, across the picture, in millimetres."""
        seen, away = self.see(view, positions[self.ids])
        points = (self.at - seen) * (1000 * away / (LENS * self.size))[:, None]
        a, b, along = edges[:, 0].astype(int), edges[:, 1].astype(int), edges[:, 2:]
        seen, away = self.see(view, positions[a] * (1 - along) + positions[b] * along)
        # Along an edge a place can be anywhere.
        missed = (self.outline - seen)[np.arange(len(edges)), self.ways] if len(edges) else np.zeros(0)
        return points, missed * 1000 * away / (LENS * self.size)

    def sight(self, view, positions, edges):
        """For each direction in which a mark was seen, what of a move of every vertex counts
        along it, how much is missing, and how unsure that is; in metres."""
        right, up, _ = Rotation.from_rotvec(view[:3]).as_matrix()
        points, sides = self.misses(view, positions, edges)
        a, b, along = edges.T
        vertices = np.r_[self.ids, self.ids, a, b].astype(int)
        shares = np.r_[np.ones(2 * len(self.ids)), 1 - along, along]
        count = len(self.ids)
        rows = np.r_[np.arange(2 * count), np.tile(2 * count + np.arange(len(edges)), 2)]
        down = np.r_[np.repeat([0, 1], count), self.ways, self.ways]
        ways = shares[:, None] * np.where(down[:, None], -up, right)
        ways = coo_matrix(
            (ways.ravel(), (np.repeat(rows, 3), (3 * vertices[:, None] + np.arange(3)).ravel())),
            (2 * count + len(edges), positions.size),
        )
        unsure = np.r_[self.unsure, self.unsure, np.full(len(edges), EDGE)]
        return ways.tocsc(), np.r_[points.T.ravel(), sides] / 1000, unsure


def mix(head, pictures, cost=None):
    """The place of the head in each picture and the shares of the shapes, by turns with where
    the edges are. Without a cost it is our head as it is."""
    base = head.rest if cost is None else head.rest + head.average
    count, views = len(head.shapes), 6 * len(pictures)
    found = np.zeros(views + count)
    found[1:views:6] = [picture.turned for picture in pictures]
    found[5:views:6] = 1.85
    scale = np.r_[np.tile([0.01] * 5 + [0.1], len(pictures)), np.ones(count)]
    edges = [np.zeros((0, 3)) for _ in pictures]
    for turn in range(30):
        used = np.unique(np.concatenate([np.r_[p.ids, e[:, :2].astype(int).ravel()] for p, e in zip(pictures, edges)]))
        rest, shapes = base[used], head.shapes[:, used]
        here = np.zeros_like(base)

        def misses(x):
            here[used] = rest + np.tensordot(x[views:], shapes, 1)
            missed = [(cost or 0) * x[views:]]
            for picture, view, edge in zip(pictures, x[:views].reshape(-1, 6), edges):
                points, sides = picture.misses(view, here, edge)
                missed += [(points / picture.unsure[:, None]).ravel(), sides / EDGE]
            return np.concatenate(missed)

        # First where the head is, and only then what it looks like.
        start, free = found.copy(), views if turn == 0 or cost is None else len(found)
        part = lambda x: misses(np.r_[x, start[free:]])
        found[:free] = least_squares(part, start[:free], x_scale=scale[:free], loss="soft_l1", f_scale=2).x
        if turn > 1 and np.abs((found - start) / scale).max() < 0.1:
            break
        positions = base + np.tensordot(found[views:], head.shapes, 1)
        edges = [p.edges(view, positions) for p, view in zip(pictures, found[:views].reshape(-1, 6))]
    return found[:views].reshape(-1, 6), found[views:]


def summary(misses):
    return {"median mm": round(float(np.median(misses)), 2), "largest mm": round(float(misses.max()), 2)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("gnm", type=Path)
    parser.add_argument("rest", type=Path)
    parser.add_argument("name")
    parser.add_argument("--cost", type=float, default=1, help="of a shape one deviation from the mean")
    parser.add_argument("--free", type=float, default=0.01, help="how much of the rest the skin makes good")
    args = parser.parse_args()
    path = HERE / f"{args.name}.json"
    marks = json.loads(path.read_text())
    points = json.loads((HERE / "points.json").read_text())
    gnm = [np.load(args.gnm / f"gnm_{part}.npz", allow_pickle=False) for part in ("body", "head")]
    head = Head(*gnm, np.fromfile(args.rest / f"{args.name}.f32", "<f4").reshape(-1, 3))
    pictures = [Picture(head, picture, points) for picture in marks["pictures"]]

    def errors(views, positions):
        """For each picture, how far each mark and each place on the outline is off."""
        found = []
        for picture, view in zip(pictures, views):
            across, sides = picture.misses(view, positions, picture.edges(view, positions))
            found.append((np.linalg.norm(across, axis=1), abs(sides)))
        return found

    def summaries(views, positions):
        return [summary(np.concatenate(missed)) for missed in errors(views, positions)]

    # As it was, in the best place it can have.
    before = mix(head, pictures)[0]
    record = {"before": summaries(before, head.rest)}
    views, shares = mix(head, pictures, args.cost)
    moves = head.average + np.tensordot(shares, head.shapes, 1)
    mixed = head.rest + moves
    record["mixed"] = summaries(views, mixed)
    record["largest share"] = round(float(abs(shares).max()), 2)
    sights = [p.sight(v, mixed, p.edges(v, mixed)) for p, v in zip(pictures, views)]
    moves += head.eased([*sights, head.closed(moves)], args.free)
    # A lid turns a little with the eye: once more, now without the marks.
    moves = head.unfolded(moves + head.eased([head.closed(moves)], args.free))
    moves = head.rounded(moves, [points["left lobe"], points["right lobe"]])
    record["fitted"] = summaries(views, head.rest + moves)
    record["largest move mm"] = round(float(1000 * np.linalg.norm(moves, axis=1).max()), 1)
    record["views"] = np.round(views, 5).tolist()
    marks["fit"] = record
    path.write_text(json.dumps(marks, indent="\t") + "\n")
    rows = np.round(1e6 * np.r_[moves, head.joined(moves)]).astype(int)
    moved = np.flatnonzero(rows.any(1))
    assert abs(rows).max() < 2**15, "a vertex moves more than 32 mm"
    np.c_[moved.astype("<u2"), rows[moved].astype("<i2").view("<u2")].astype("<u2").tofile(HERE / f"{args.name}.bin")
    print(json.dumps(record, indent="\t"))
    for number, (picture, (missed, _)) in enumerate(zip(pictures, errors(views, head.rest + moves))):
        for name, error in sorted(zip(picture.names, missed), key=lambda p: -p[1])[:5]:
            print(f"picture {number}, {name}: {error:.2f} mm")
