#!/bin/bash
# Make a photographed layer of a figure again, after its mesh has changed:
#
#   bash vesper/footage/make.sh <skin|beard|jeans> <kael|lyra> <work> [deps]
#
# Captures the mesh, paints the views that the layer's records list, with their
# settings and in their order, bakes them and writes layer and records. A shoot
# that <work> already holds is not painted again, so a stopped run goes on where
# it was. Begin with an empty <work> when the mesh has changed. deps is as for
# capture.mjs. Both faces take their beard from Kael's shoot in the same <work>.
set -euo pipefail
layer=$1 model=$2
mkdir -p "$3"
work=$(cd "$3" && pwd)
deps=$(cd "${4:-$(dirname "$0")/../../target/capture}" && pwd)
cd "$(dirname "$0")/../.."
shoots=$work/shoots takes=$work/$layer/$model bakes=$work/bakes

views() { node -p 'JSON.parse(fs.readFileSync(process.argv[1])).views.map((v) => v.name ?? v.view).join(process.argv[2])' "$1" "$2"; }
settings() { node -p 'const r = JSON.parse(fs.readFileSync(process.argv[1])); ["seed", "steps", "strength", "relief", "until", "lead"].filter((k) => k in r).map((k) => `--${k} ${r[k]}`).join(" ")' "$1"; }
capture() { [ -f "$shoots/$model/$1/shoot.json" ] || node vesper/capture.mjs "$1" "$model" "$deps" "$shoots"; }

# paint <shoot> <prompt> <folder of the record> [shoot to continue from]
paint() {
	capture "$1"
	local record=$3/$1.json
	if [ ! -f "$takes/$1/actor.json" ] || [ "$(views "$takes/$1/actor.json" ,)" != "$(views "$record" ,)" ]; then
		uv run vesper/paint.py "$shoots/$model/$1" "$takes/$1" "$3/$2.txt" $(settings "$record") \
			--views "$(views "$record" ,)" ${4:+--atlas "$takes/$4"}
	fi
	cp "$takes/$1/actor.json" "$record"
}

# grow <model>: once both its skin and the beard are baked. vesper/skin/<model>/eyes.json says
# where the painted eyes are: set it again after another shoot.
grow() {
	[ -f "$bakes/$1/skin.npz" ] && [ -f "$bakes/kael/beard.npz" ] || return 0
	uv run vesper/footage/grow.py "vesper/skin/$1" "$bakes/$1" "$bakes/kael" "$shoots/$1/head" "$work/skin/$1/head"
}

case $layer in
skin)
	set=vesper/skin/$model
	paint head head "$set"
	paint turntable body "$set" head
	paint torso torso "$set" turntable
	paint legs legs "$set" torso
	paint left-arm arm "$set" legs
	paint right-arm arm "$set" left-arm
	uv run vesper/footage/layers.py skin "$bakes/$model" "$shoots/$model" "$takes" --size 4096
	grow "$model"
	;;
beard)
	[ "$model" = kael ] || { echo "Lyra has Kael's beard" >&2; exit 1; }
	record=vesper/footage/kael.json
	for shoot in $(views $record " " | tr " " "\n" | cut -d/ -f1 | sort -u); do capture "$shoot"; done
	uv run vesper/footage/shoot.py "$shoots/kael" "$takes" $(settings $record) $(views $record " ")
	cp "$takes/actor.json" $record
	uv run vesper/footage/layers.py beard "$bakes/kael" "$shoots/kael" "$takes" $(views $record " ")
	grow kael
	grow lyra
	;;
jeans)
	[ "$model" = kael ] || { echo "Lyra's jeans are a link to Kael's" >&2; exit 1; }
	paint jeans jeans vesper/fabric/kael/jeans
	uv run vesper/bake.py vesper/fabric/kael/jeans "$shoots/kael/jeans=$takes/jeans" --size 1024 --wear
	;;
*)
	echo "no layer $layer" >&2
	exit 1
	;;
esac
