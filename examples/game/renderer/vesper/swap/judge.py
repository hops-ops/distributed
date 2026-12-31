# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Lay the pictures of mix.py out for judges who know nothing, and read their answers.

    uv run vesper/swap/judge.py lay <mixed> <out> [--each 3]
    uv run vesper/swap/judge.py score <out> [--set held]

lay makes the sheets of each set in <mixed>. A sheet has every base picture once, so no judge
sees two versions of one, in as many conditions as there are, and every picture is on --each
sheets. All of them get the same size, grain and compression. It writes

    <out>/judge/<sheet>/1.jpg to 8.jpg   all that a judge may see
    <out>/questions/<sheet>.txt          what to ask the judge of that sheet: question.txt
    <out>/key.json                       which picture is which

Save what each judge replies, as it is, as <out>/answers/<sheet>.json.

score compares each condition with the untouched picture of the same base, after taking
from every score what its judge says on average. ± is half of the 95% interval, p the share
of 20,000 random exchanges of the two, within one base picture, that differ as much. The
reasons are counted by the part of the body that they name.
"""

import argparse
import json
import re
from pathlib import Path

import cv2
import numpy as np

BASES = 8
SIZE = 1024
UNTOUCHED = "untouched"
WORDS = {
    "eyes": r"\b(eyes?|iris(es)?|pupils?|gaze|catchlights?|lash(es)?|eyelids?|lids?|sclera)\b",
    "brows": r"\b(eye)?brows?\b",
    "hair": r"\b(hair(line|s)?|strands?|bun|knot|braid\w*|quiff|flyaways?)\b",
    "beard": r"\b(beard|stubble|moustache|mustache|facial hair)\b",
    "skin": r"\b(skin|pores?|wrinkles?|complexion|waxy|plastic)\b",
    "ears": r"\b(ears?|earlobes?)\b",
    "mouth": r"\b(lips?|mouth)\b",
    "nose": r"\b(nose|nostrils?)\b",
    "neck": r"\b(neck|throat|collarbones?)\b",
    "clothing": r"\b(shirt|t-shirt|collar|fabric|cloth(es|ing)?|weave|sleeves?|folds?)\b",
    "light": r"\b(light(ing)?|shadows?|shading|highlights?|rim)\b",
    "shape": r"\b(proportions?|shape|anatomy|geometry|jaw|symmetr\w*)\b",
    "seam": r"\b(seams?|composit\w*|pasted|edges?|halo|mismatch\w*|blend\w*|transition)\b",
}


def finished(path, random):
    image = cv2.resize(cv2.imread(str(path)), (SIZE, SIZE), interpolation=cv2.INTER_AREA).astype(np.float32)
    grain = cv2.GaussianBlur(random.normal(0, 1, (SIZE, SIZE)).astype(np.float32), (0, 0), 0.6)
    return np.clip(image + 1.6 * grain[..., None] / grain.std(), 0, 255).astype(np.uint8)


def lay(args):
    random = np.random.default_rng(20261230)
    question = (Path(__file__).parent / "question.txt").read_text()
    questions = args.out / "questions"
    questions.mkdir(parents=True)
    key = {}
    sets = sorted(p.name for p in args.mixed.iterdir() if p.is_dir())
    conditions = {kind: sorted({p.stem.split("-", 1)[1] for p in (args.mixed / kind).glob("*.png")}) for kind in sets}
    names = iter(random.permutation(args.each * sum(map(len, conditions.values()))) + 1)
    for kind, among in conditions.items():
        count = len(among)
        # Each base picture goes through one order of the conditions, --each times, from a start
        # of its own, or one that as few others share as possible: a sheet has no condition much
        # more often than another, so all judges see about the same mix.
        turns = np.zeros((BASES, args.each * count), int)
        for block in range(args.each):
            order, start = random.permutation(count), random.permutation(np.arange(max(BASES, count)) % count)[:BASES]
            for i in range(count):
                turns[:, block * count + i] = order[(start + i) % count]
        for sheet in range(args.each * count):
            name = f"{next(names):02}"
            folder = args.out / "judge" / name
            folder.mkdir(parents=True)
            (questions / f"{name}.txt").write_text(question.format(folder=folder.resolve(), count=BASES))
            for place, base in enumerate(random.permutation(BASES), 1):
                condition = among[turns[base, sheet]]
                image = finished(args.mixed / kind / f"{base}-{condition}.png", random)
                cv2.imwrite(str(folder / f"{place}.jpg"), image, [cv2.IMWRITE_JPEG_QUALITY, 92])
                key[f"{name}/{place}.jpg"] = {"set": kind, "base": int(base), "condition": condition}
    (args.out / "key.json").write_text(json.dumps(key, indent="\t") + "\n")
    print(f"{len(key)} pictures on {len(key) // BASES} sheets")


def answers(folder, key):
    """A score for every picture in the key, or a list of what has to be asked again."""
    rows, wrong = [], []
    for sheet in sorted({file.split("/")[0] for file in key}):
        try:
            text = (folder / f"{sheet}.json").read_text()
            given = json.loads(text[text.index("[") : text.rindex("]") + 1])
            given = {Path(one["file"]).name: (float(one["drawn"]), str(one["why"])) for one in given}
            assert len(given) == BASES, f"{len(given)} pictures"
            assert all(0 <= drawn <= 100 for drawn, _ in given.values()), "a score outside 0 to 100"
            rows += [(sheet, key[f"{sheet}/{name}"], *one) for name, one in given.items()]
        except (OSError, ValueError, KeyError, TypeError, AssertionError) as error:
            wrong.append(f"{sheet}: {type(error).__name__} {error}")
    if wrong:
        raise SystemExit("No result, ask these again:\n" + "\n".join(wrong))
    return rows


def score(args):
    key = json.loads((args.out / "key.json").read_text())
    key = {file: what for file, what in key.items() if what["set"] == args.set}
    if not key:
        raise SystemExit(f"no sheets of the set {args.set}")
    rows = answers(args.out / "answers", key)
    judges = np.array([row[0] for row in rows])
    base = np.array([row[1]["base"] for row in rows])
    condition = np.array([row[1]["condition"] for row in rows])
    drawn = np.array([row[2] for row in rows])
    even = drawn - np.array([drawn[judges == judge].mean() for judge in judges]) + drawn.mean()
    print(f"{args.set}: {len(rows)} scores of {len(set(judges))} judges, who differ by {np.std([drawn[judges == j].mean() for j in set(judges)]):.0f} points")
    random = np.random.default_rng(1)

    # The untouched picture first, and from there how much a condition changes it.
    mean = {name: even[condition == name].mean() for name in sorted(set(condition))}
    names = sorted(mean, key=lambda name: (name != UNTOUCHED, abs(mean[name] - mean[UNTOUCHED])))
    print(f"{'condition':12}{'drawn':>7}{'change':>8}{'±':>6}{'p':>8}")
    for name in names:
        line = f"{name:12}{drawn[condition == name].mean():7.0f}"
        if name != UNTOUCHED:
            real, error, chance = 0, 0, np.zeros(20000)
            for b in range(BASES):
                part, whole = (even[(base == b) & (condition == c)] for c in (name, UNTOUCHED))
                real += (part.mean() - whole.mean()) / BASES
                error += (part.var(ddof=1) / len(part) + whole.var(ddof=1) / len(whole)) / BASES**2
                mixed = random.permuted(np.tile(np.r_[part, whole], (len(chance), 1)), axis=1)
                chance += (mixed[:, : len(part)].mean(1) - mixed[:, len(part) :].mean(1)) / BASES
            hits = (np.abs(chance) >= abs(real) - 1e-9).sum()
            line += f"{real:+8.0f}{1.96 * error**0.5:6.0f}{(hits + 1) / (len(chance) + 1):8.3f}"
        print(line)
    print("\nHow often a reason names a part, of the pictures in a condition, %")
    print(f"{'':10}" + "".join(f"{name[:9]:>10}" for name in names))
    for part, words in WORDS.items():
        named = np.array([bool(re.search(words, row[3], re.I)) for row in rows])
        print(f"{part:10}" + "".join(f"{100 * named[condition == name].mean():10.0f}" for name in names))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("lay")
    command.add_argument("mixed", type=Path)
    command.add_argument("out", type=Path)
    command.add_argument("--each", type=int, default=3)
    command = commands.add_parser("score")
    command.add_argument("out", type=Path)
    command.add_argument("--set", default="held")
    args = parser.parse_args()
    lay(args) if args.command == "lay" else score(args)
