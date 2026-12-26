// 100STYLE Neutral takes, fetched by fetch-style.py. This reader intentionally
// targets only that release's 23-joint, centimetre, 60 Hz YXZ BVH layout.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';

// Pin unpacked bytes even if pack.mjs --write is run on a prefilled cache.
const hashes = {
    BR: '5661951058a5ec50e02a6708a5f9d3ccd09ff768051584cac9611aee8402ea13',
    BW: 'cfa225ff3a29a38d11ecd1b72fa0d917ca6c3dc3b24b3d09a4cb5c28ee9dc5b9',
    FR: 'f46ca526027a3654c8939a0123413f6008906fb32125d5e885eafcaa830831cb',
    FW: '2f28800baa299547c42c257d1c926172542a1e69b46a3d3e6aa0aded0e9b40f6',
    ID: '71aead2e3246bdb47a5b839cb3e60e0574e9a1a046c071cc147e2922a35f259f',
    SR: '804046d4d29109515fa3f6268f85873bab1dc3d08b87dabbe644eddbf00aec71',
    SW: '07225ded6df11c4eb97a7b42e6121a9e985ae7e8d0f56f9ca971429f9c507ad9',
};

// Zero-based right/left/right contacts. Idle uses an arbitrary four-second hold.
// Heading is the desired direction of travel in the +Z forward, +X left rig.
const cuts = [
    ['Idle',      'ID', 480,  600,  720, 0],
    ['Walk',      'FW', 536,  576,  614, 0],
    ['Run',       'FR', 473,  499,  522, 0],
    ['BackWalk',  'BW', 6084, 6118, 6153, Math.PI],
    ['BackRun',   'BR', 1318, 1341, 1360, Math.PI],
    ['RightWalk', 'SW', 5539, 5576, 5613, -Math.PI / 2],
    ['RightRun',  'SR', 2732, 2758, 2771, -Math.PI / 2],
];
const sourceParent = [-1, 0, 1, 2, 3, 4, 5, 4, 7, 8, 9, 4, 11, 12, 13, 0, 15, 16, 17, 0, 19, 20, 21];
const parent = [-1, 0, 1, 2, 3, 4, 3, 6, 7, 8, 3, 10, 11, 12, 0, 14, 15, 16, 0, 18, 19, 20];
// Mapping in world space folds Chest3 into the shorter Vesper spine.
const sourceJoint = [0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22];

function mirror(frames) {
    // Reflection in the sagittal plane, swapping limbs and shifting half a
    // period to keep the right footfall on phase zero.
    const swap = [0, 1, 2, 3, 4, 5, 10, 11, 12, 13, 6, 7, 8, 9, 18, 19, 20, 21, 14, 15, 16, 17];
    return frames.map((_, i) => {
        const { hips: [x, y, z], rotations } = frames[(i + frames.length / 2) % frames.length];
        return {
            hips: [-x, y, z],
            rotations: swap.map(j => {
                const [a, b, c, d] = rotations[j];
                return [a, -b, -c, d];
            }),
        };
    });
}

export async function style({ THREE, cache, names, rest }) {
    const { Vector3: V, Quaternion: Q, Euler } = THREE;
    assert.equal(names.length, parent.length);
    assert.equal(names[16], 'right_foot');
    const bind = rest.map(v => new V(...v));
    const up = new V(0, 1, 0);
    const forward = new V(0, 0, 1);
    // A BVH wrist has no fingers. Derive the grip axes from Kael's middle
    // knuckle and index-minus-pinky bind offsets, matching the equipment rig.
    function palm(x, y) {
        x.normalize();
        y.projectOnPlane(x).normalize();
        return new Q().setFromRotationMatrix(new THREE.Matrix4().makeBasis(x, y, x.clone().cross(y)));
    }
    function carry(world, arm, side) {
        // Open up the unarmed capture a little for the sword and shield.
        world[arm].premultiply(new Q().setFromAxisAngle(forward, side * 0.13));
        const elbow = arm + 1;
        world[elbow].premultiply(new Q().setFromAxisAngle(up, side * 0.15));
        const forearm = bind[arm + 2].clone().applyQuaternion(world[elbow]).normalize();
        const grip = palm(new V(side * 0.067, -0.063, 0.034), new V(side * 0.016, 0.020, 0.062));
        // With a bent elbow, relax the wrist so the blade clears the face.
        const reach = forearm.z;
        const finger = new V(forearm.x * 0.4, -1 + 0.43 * reach, 0.83 * reach);
        world[arm + 2] = palm(finger, new V(side * 0.24, 0, 1)).multiply(grip.invert());
    }
    const clips = [];
    for (const [name, code, start, mid, end, direction] of cuts) {
        const source = 'Neutral_' + code + '.bvh';
        const data = await readFile(join(cache, source));
        const sha256 = createHash('sha256').update(data).digest('hex');
        assert.equal(sha256, hashes[code], 'Unexpected capture in ' + source);
        const [header, motion] = data.toString().split('MOTION');
        const offsets = [...header.matchAll(/(?:ROOT|JOINT) \w+\s+{\s+OFFSET (.*)/g)]
            .map(m => new V(...m[1].trim().split(/\s+/).map(Number)).multiplyScalar(0.01));
        const [, rate, ...rows] = motion.trim().split(/\r?\n/);
        assert.equal(offsets.length, sourceParent.length);
        assert.ok(Math.abs(parseFloat(rate.split(':')[1]) - 1 / 60) < 1e-6);
        const scale = (bind[15].length() + bind[16].length()) /
            (offsets[16].length() + offsets[17].length());

        // Align each A-pose segment with its own captured T-pose axis before
        // rotating it into the scene. Wrists follow forearms for fixed grips.
        const correction = names.map(() => new Q());
        for (const i of [6, 7, 8, 10, 11, 12, 14, 15, 18, 19]) {
            correction[i].setFromUnitVectors(bind[i + 1].clone().normalize(),
                offsets[sourceJoint[i + 1]].clone().normalize());
        }

        function read(i) {
            const row = rows[i].trim().split(/\s+/).map(Number);
            assert.equal(row.length, 72);
            const q = [];
            for (const [j, p] of sourceParent.entries()) {
                const [y, x, z] = row.slice(3 + 3 * j, 6 + 3 * j).map(v => v * Math.PI / 180);
                q[j] = new Q().setFromEuler(new Euler(x, y, z, 'YXZ'));
                if (p >= 0) q[j].premultiply(q[p]);
            }
            return { hips: new V(...row).multiplyScalar(0.01), q };
        }
        const first = read(start);
        const origin = first.hips.clone().setY(0);
        const path = read(end).hips.sub(origin).setY(0);
        const axis = name === 'Idle' ? new V(0, 0, 1).applyQuaternion(first.q[0]) : path;
        const align = new Q().setFromAxisAngle(up, direction - Math.atan2(axis.x, axis.z));
        function pose(i) {
            const { hips, q } = read(i);
            hips.sub(origin).addScaledVector(path, -(i - start) / (end - start))
                .applyQuaternion(align).multiplyScalar(scale);
            const world = sourceJoint.map((j, k) => align.clone().multiply(q[j]).multiply(correction[k]));
            // The capture subject watches the floor, especially on the
            // backwards takes. Retain some glance while looking into play.
            for (const k of [4, 5]) {
                const gaze = new Euler().setFromQuaternion(world[k], 'YXZ');
                gaze.x *= k === 4 ? 0.47 : 0.16;
                gaze.y *= 0.45;
                world[k].setFromEuler(gaze);
            }
            carry(world, 7, -1);
            carry(world, 11, 1);
            const local = world.map((rot, j) =>
                j === 0 ? rot : world[parent[j]].clone().invert().multiply(rot));
            return { hips, local };
        }
        function blend(a, b, t) {
            a.hips.lerp(b.hips, t);
            a.local.forEach((q, i) => q.slerp(b.local[i], t));
            return a;
        }
        function sample(t) {
            const i = mid + (2 * t - 1) * (t <= 0.5 ? mid - start : end - mid);
            const a = Math.floor(i);
            return blend(pose(a), pose(a + 1), i - a);
        }
        // Borrow frames on either side of the cut for a smooth loop. Warp the
        // two steps separately, sampling the half-open interval [0,1).
        const count = 2 * Math.round((end - start) / 2);
        const frames = Array.from({ length: count }, (_, i) => {
            const t = i / count, d = Math.min(t, 1 - t), width = 0.1;
            const frame = sample(t);
            if (d < width) blend(frame, sample(t < 0.5 ? t + 1 : t - 1),
                (1 - Math.sin(d / width * Math.PI / 2)) / 2);
            return frame;
        });

        // Measure sole clearance in the fitted rig (heel and ball pivots
        // from Vesper's plantLeg). Preserve flight time for running cycles.
        const mean = new V();
        const floor = frames.map(({ hips, local }) => {
            mean.addScaledVector(hips, 1 / count);
            return Math.min(...[14, 18].map(k => {
                const thigh = local[0].clone().multiply(local[k]);
                const shin = thigh.clone().multiply(local[k + 1]);
                const foot = shin.clone().multiply(local[k + 2]);
                const ankle = hips.y + bind[k].clone().applyQuaternion(local[0]).y
                    + bind[k + 1].clone().applyQuaternion(thigh).y
                    + bind[k + 2].clone().applyQuaternion(shin).y;
                const height = bind[0].y + bind[k].y + bind[k + 1].y + bind[k + 2].y;
                const size = bind[k + 3].length() / 0.145;
                // In a forward stride the foot rolls onto the articulated
                // toe. During lateral/backward push-off favour the full sole.
                if (direction !== 0) {
                    return ankle + Math.min(...[-0.074, 0.197].map(z =>
                        new V(0, -height, z * size).applyQuaternion(foot).y));
                }
                const heel = new V(0, -height, -0.074 * size).applyQuaternion(foot).y;
                const toe = bind[k + 3];
                const extension = new V(0, -height - toe.y, 0.197 * size - toe.z);
                const ball = toe.clone().applyQuaternion(foot).y
                    + extension.applyQuaternion(local[k + 3]).applyQuaternion(foot).y;
                return ankle + Math.min(heel, ball);
            }));
        });
        const baseline = Math.min(...floor);
        const samples = frames.map(({ hips, local }, i) => {
            hips.x -= mean.x;
            hips.z -= mean.z;
            // Force contact at phase 0 and 1/2, release at push-off.
            const step = (i * 2 / count) % 1;
            const flight = name.endsWith('Run') ? THREE.MathUtils.smoothstep(step, 0.55, 0.78)
                * (1 - THREE.MathUtils.smoothstep(step, 0.82, 1)) : 0;
            hips.y -= bind[0].y + floor[i] - flight * (floor[i] - baseline);
            return { hips: hips.toArray(), rotations: local.map(q => q.normalize().toArray()) };
        });
        const clip = { name, duration: count / 60, frames: samples, source, sha256,
            range: { start, mid, end } };
        if (code.startsWith('S')) clips.push({ ...clip, name: name.replace('Right', 'Left'),
            range: { ...clip.range, mirrored: true }, frames: mirror(samples) });
        clips.push(clip);
    }
    return clips;
}
