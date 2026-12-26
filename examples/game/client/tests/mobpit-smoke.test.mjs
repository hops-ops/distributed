// Smoke (ARMS-REQ-015, ARMS-AC-015.1): the one shape the room and this client place alike, and the one test of
// sight (sight.ts `clear`) that every looker asks, blinded by a cloud while it hangs; rounds, blasts and sound pass.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { CLOUD, Clouds, END, LIFE_MS, START, blocking, blocks, centreOf, drawn, within } from '../src/mobpit/arms/smoke.ts';
import { clear, solid, useWorld } from '../src/mobpit/arms/sight.ts';

const cases = JSON.parse(readFileSync(new URL('./smoke-cases.json', import.meta.url), 'utf8'));

/** A page's clouds on a clock the test turns, with scene points taken as the room's (a room at the origin). */
function page() {
	const clock = { now: 100 };
	const clouds = new Clouds((_c, p) => [p.x, p.z, p.y], { now: () => clock.now });
	return { clock, clouds };
}
const at = (x, y, z) => ({ x, y: z, z: y }); // a room point as a scene point

test('a_line_through_a_volume_is_blocked', () => {
	useWorld(undefined);
	const { clock, clouds } = page();
	const eye = at(-10, 0, 1.6), target = at(10, 0, 1.2), beside = at(10, 6, 1.2);
	assert.ok(clear(eye, target), 'nothing between before any smoke');
	clouds.heard({ by: 7, cloud: 1, what: START, x: 0, y: 0, z: 0, age: 0 }, [0, 0], clock.now);
	assert.ok(clear(eye, target), 'at the burst it has not grown');
	clock.now += 0.3;
	assert.ok(!clear(eye, target), 'grown a little, the line through its middle is blocked');
	clock.now += 1.2;
	assert.ok(!clear(eye, target) && clear(eye, beside), 'grown: through it blocked, past it clear');
	// Both ways alike, and to a body inside it.
	assert.ok(!clear(target, eye) && !clear(eye, at(0.5, 0.5, 1.2)));
	// Rounds, blasts and sound ask the world alone, and pass through.
	assert.ok(solid(eye, target), 'a blast or a round passes through smoke');
	// Gone at the end of its life, on this client's clock, with or without the room's word.
	clock.now += 11.9;
	assert.ok(!clear(eye, target), 'still there just before its end');
	clock.now += 0.2;
	clouds.step(clock.now);
	assert.ok(clear(eye, target) && clouds.live.size === 0, 'gone at 13.5 s');
	assert.equal(clouds.ended.at(-1).told, false);
	// The room's end comes first when the round ends early.
	clouds.heard({ by: 7, cloud: 2, what: START, x: 0, y: 0, z: 0, age: 4000 }, [0, 0], clock.now);
	assert.ok(!clear(eye, target), 'a newcomer told of a cloud 4 s old is blinded at once');
	clouds.heard({ by: 7, cloud: 2, what: END, x: 0, y: 0, z: 0, age: 0 }, [0, 0], clock.now);
	assert.ok(clear(eye, target) && clouds.ended.at(-1).told, 'the room ended it');
	// A cloud already past its life is not placed.
	clouds.heard({ by: 7, cloud: 3, what: START, x: 0, y: 0, z: 0, age: LIFE_MS }, [0, 0], clock.now);
	assert.equal(clouds.live.size, 0);
});

test('the room and this client place one cloud and block the same lines (shared cases)', () => {
	assert.deepEqual([CLOUD.growMs, CLOUD.holdMs, CLOUD.radius * 2, CLOUD.lift, CLOUD.margin, CLOUD.inside, CLOUD.perFighter, CLOUD.perRoom], [1500, 12000, 5, 1, 0.25, 1, 2, 8]);
	for (const [age, r, rb] of cases.radius) {
		assert.ok(Math.abs(drawn(age) - r) < 1e-5, `drawn at ${age}: ${drawn(age)} against ${r}`);
		assert.ok(Math.abs(blocking(age) - rb) < 1e-5, `blocking at ${age}`);
	}
	const centre = centreOf(cases.burst);
	for (const [age, a, b, answer] of cases.blocks) assert.equal(blocks(centre, age, a, b), answer, `${age} ms ${a} → ${b}`);
	assert.ok(cases.blocks.some((c) => c[3]) && cases.blocks.some((c) => !c[3]));
});

test('from inside a cloud one sees no farther than a metre, and nobody outside sees in', () => {
	const c = [0, 0, 1], full = 5000;
	assert.equal(CLOUD.inside, 1);
	assert.ok(within(c, full, [0.5, 0, 1]) && !within(c, full, [2.3, 0, 1]));
	assert.ok(!blocks(c, full, [0, 0, 1], [0.95, 0, 1]), 'within a metre inside: seen');
	assert.ok(blocks(c, full, [0, 0, 1], [1.05, 0, 1]), 'beyond a metre inside: hidden');
	assert.ok(blocks(c, full, [0, 0, 1], [9, 0, 1]) && blocks(c, full, [9, 0, 1], [0, 0, 1]), 'out of it and into it: hidden both ways');
	// The drawn sphere reaches the margin beyond the blocking one: a line through only that edge is not blocked.
	const edge = blocking(full) + CLOUD.margin / 2;
	assert.ok(!blocks(c, full, [-9, edge, 1], [9, edge, 1]) && drawn(full) > edge);
});

test('two rooms can generate the same cloud id without one ending the other',()=>{
	const clouds=new Clouds((c,p)=>[p.x-c.base[0],p.z-c.base[1],p.y]);
	const report={by:1001,cloud:1,what:START,x:0,y:0,z:0,age:0};
	clouds.heard(report,[0,0],10);
	clouds.heard(report,[40,0],10);
	assert.equal(clouds.live.size,2);
	clouds.heard({...report,what:END},[40,0],12);
	assert.equal(clouds.live.size,1);
	assert.equal(clouds.inside({x:0,y:1,z:0},12),true);
	clouds.clear();
});
