#!/usr/bin/env bash
# Take the pictures of the part swap: both people from four sides, in the Portrait light.
#
#   vesper/swap/shoot.sh <out> [outfit]
#
# The outfit is Everyday unless said otherwise; "Everyday+cut=6" gives both short hair that
# leaves face, ears and neck free (../../client/tests/vesper-portrait.mjs).
#
# ours/<n>.png   the creator's still, untouched
# again/<n>.png  the same person turned one and a half degrees further, for the seam control
# parts/<n>.png  what each pixel of `ours` shows: the kind of surface (shade.wgsl) and, on a
#                face, the place on its quarter of the skin atlas
# depth/<n>.png  how far away it is, half a metre to two and a half, in 16 bits over two
#                channels
#
# n is 0 to 3 for Kael and 4 to 7 for Lyra: from the front, and turned 30, 60 and 90 degrees
# to the lamp. The passes are of the first frame of the still, so of the very same pose.
# Needs the renderer in client/public/mobpit-renderer and the models of renderer/build.sh.
set -euo pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd)
outfit=${2:-Everyday}
cd "$(dirname "$0")/../.."
models="$PWD/target/kael.glb,$PWD/target/lyra.glb"
cd ../client
shots() {
	node -e 'const [more, outfit] = [Number(process.argv[1]), process.argv[2]];
		console.log(JSON.stringify([0, 1].flatMap(body => [0, 30, 60, 90].map(turn =>
			[outfit, "Default", -(turn + more) * Math.PI / 180, 1, body, 0, 4, 3]))));' "$1" "$outfit"
}
take() {
	SHOTS=$(shots "$2") STILL=$3 PATCH=$4 SIZE=1536 VIEW=1536 FRESH=1 node tests/vesper-portrait.mjs "$out/$1" "x=$models"
	for n in 0 1 2 3 4 5 6 7; do mv "$out/$1/$n-x.png" "$out/$1/$n.png"; done
	rm "$out/$1/sheet.jpg"
}
pass() {
	node -e 'console.log(JSON.stringify([
		["return of_room(vec4(mix(hit,u.fog_color.rgb,fog),coverage));",
			"if coverage<.5 {discard;} let look=fragment_surface; let far=-look.view_position.z; return vec4(" + process.argv[1] + ",1.);"],
		["fn transform_output(value:vec4<f32>)->vec4<f32>{return vec4(value.rgb,1.);}",
			"fn transform_output(value:vec4<f32>)->vec4<f32>{return vec4(0.,0.,0.,1.);}"],
		["    return vec4(c,1.);\n", "    return vec4(textureLoad(input_texture,p,0).rgb,1.);\n"]]));' "$1"
}
take ours 0 80 '[]'
take again 1.5 80 '[]'
take parts 0 8 "$(pass '(kind+1.)/32.,select(vec2(0.),vec2(2.*look.uv.x,2.*look.uv.y-1.),kind==1.)')"
take depth 0 8 "$(pass 'floor(clamp(.5*far-.25,0.,1.)*255.)/255.,fract(clamp(.5*far-.25,0.,1.)*255.),1.')"
