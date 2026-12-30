/**
 * Mob Pit page: Babylon scene over `createMobPitClient`.
 *
 * What to look at: rooms are celld Durable Objects on a near-infinite
 * seeded grid, laid out as one continuous world (room `(x, y)` at
 * `(x, y) × ROOM_SIZE`): the rooms around yours are drawn from the seeded
 * layout (`pitRoom`, Rust as WASM: biome floor, walls, doorways, pillars),
 * so you see into the next room before you go. Walk through a doorway (the
 * gaps in the middle of each wall) and you are simply in the next room —
 * the room hands you over at the same world point; nothing moves. A
 * floating origin at your room keeps coordinates small. The minimap (bottom right) shows every known room
 * live — active, dormant (just left), hibernated (asleep in storage) — from
 * the `zone_status` read model. Come back to a room after it slept: it
 * wakes from its snapshot with the mobs you left (toast). Kill a mob
 * (Space): the grey "saving…" popup turns into "+XP saved ✓" when the kill
 * settled in your Crawler cell. The debug overlay (O) shows which celld
 * node and isolate run the room — celld decides, the game never does.
 *
 * Network panel (the HUD): latency / jitter / loss sliders apply to every
 * room on celld (each room object delays its sockets' frames both ways);
 * your capsule is predicted (the Rust step as WASM) and reconciled — P
 * turns prediction off to feel the raw round trip, G shows the server's
 * authoritative position as a wireframe ghost, and the readout counts
 * pending inputs and corrections. The ring on the floor is your interest
 * radius: mobs and players beyond it are not replicated to you.
 *
 * Next door: the 8 rooms around yours are watched (their mobs drawn where
 * they are) without keeping them awake. "Wake rooms in reach" (N, on by
 * default, remembered): walk toward a doorway and the room behind it wakes
 * and stays live until you walk away (minimap: solid cyan border = kept
 * awake, dashed = watched only).
 */
import type { StandardMaterial } from '@babylonjs/core/Materials/standardMaterial';
import { DynamicTexture } from '@babylonjs/core/Materials/Textures/dynamicTexture';
import { Color3, Color4 } from '@babylonjs/core/Maths/math.color';
import { Scene } from '@babylonjs/core/scene';
import { Vector3 } from '@babylonjs/core/Maths/math.vector';
import { Mesh } from '@babylonjs/core/Meshes/mesh';
import { VertexData } from '@babylonjs/core/Meshes/mesh.vertexData';
import { CreateBox } from '@babylonjs/core/Meshes/Builders/boxBuilder.js';
import { CreateCapsule } from '@babylonjs/core/Meshes/Builders/capsuleBuilder.js';
import { CreateCylinder } from '@babylonjs/core/Meshes/Builders/cylinderBuilder.js';
import { CreateDisc } from '@babylonjs/core/Meshes/Builders/discBuilder.js';
import { CreateGround } from '@babylonjs/core/Meshes/Builders/groundBuilder.js';
import { CreatePlane } from '@babylonjs/core/Meshes/Builders/planeBuilder.js';
import { CreateSphere } from '@babylonjs/core/Meshes/Builders/sphereBuilder.js';
import { CreateTube } from '@babylonjs/core/Meshes/Builders/tubeBuilder.js';
import { TransformNode } from '@babylonjs/core/Meshes/transformNode';
// Side effect: Mesh.prototype.createInstance (room chunks instance templates).
import '@babylonjs/core/Meshes/instancedMesh';
import { InputPacer, type RenderedEntity } from '@hops-ops/distributed/game';
import {
	applyLod,
	createRing,
	createStage,
	lodOf,
	lodTemplates,
	material,
	ViewFrustum,
	type Lod
} from '@hops-ops/distributed-game-babylon';

import {
	PIT_RULES,
	PIT_WORLD,
	isMob,
	isPit,
	isPlayer,
	mobFields,
	PATTERNS,
	pitFields,
	playerFields,
	type PitFields,
	type ContentPack,
	type PitInput,
	type Ramp,
	type RoomTerrain
} from '#mobpit';
import { cityStanding, ruins, whole } from './pieces.ts';
import { host, pitSession } from './host.ts';
import { exploreIdle, waitsForRoom } from './idle-input.ts';
import { Hud } from '../shared/hud.ts';
import { activeGamepad, cameraRelative, InputSampler, PAD, rightStick, toAxis } from '../shared/input.ts';
import { chargeButtons, chargeFireTime, keyboardCharge, type Charge } from './charges.ts';
import { pitButtons, SwingCue } from './combat.ts';
import { FieldPad } from './field-pad.ts';
import { easeOutCubic, Pool, Trauma, tween } from '../shared/feel.ts';
import { BIOME_COLOR, createMobPitPanels, div } from './panels.ts';
import { prepareRooms } from './room-preparation.ts';
import { surveyPoint } from './map-topography.ts';
import {
	SLAM_RINGS, SLAM_SEGMENTS, SLAM_VERTICES, SLAM_INDEX_COUNT, slamSurface,
	STRIKE_RINGS, STRIKE_SAMPLES, STRIKE_VERTICES, STRIKE_INDEX_COUNT, strikeSurface
} from './strike-surface.ts';
import { FallbackWater, type WaterWalkerSample } from './fallback-water.ts';
import { FallbackGround, tunnelCamera } from './fallback-earth.ts';
import { exposedRock } from './fallback-rock.ts';
import { blastDebris } from './fallback-burst.ts';
import { BURST, SMOKE } from './arms/thrown.ts';
import type { EarthView } from './earth.ts';
import type { FallbackHabitat, HabitatDressing } from './fallback-habitats.ts';
import { habitatHeading, habitatShortcut, nextSolarHour } from './habitat-heading.ts';
import { weatherModes, weatherPhases } from './sky-settings.ts';
import { arrivalBearing, BIOME_LIGHT, recoveryCamera, roomSkyAt, roomWallPieces, trenchShafts, SKY } from './presentation.ts';
import {
	createMobPitClient,
	DEFAULT_ZONE,
	parseRoom,
	ROOM_SIZE,
	roomZone,
	TIERS,
	withoutHomeCopies,
	type ShotRecord
} from './client.ts';

/** The rooms' floor, generated from the simulation's constants (`game_sim::mobpit::pit_world`). */
const { half: HALF, playerRadius: PLAYER_RADIUS, pillars: PILLARS } = PIT_WORLD;
/** Rooms drawn around yours (2 → 5×5). */
const ROOM_VIEW = 2;
/** Wall thickness and height (m), drawn just outside each room's floor:
 * the box a laser bounces off (`game_sim::mobpit::room_colliders`). */
// Sink the base under the tapered bank, with the collision top unchanged.
const WALL_H = PIT_WORLD.wallHeight - PIT_WORLD.waterLevel;
const MARKER_DEPTH = 0.15;
const MARKER_HEIGHT = 0.08;
/** Swing cone, from the server's rules: reach to a mob's edge, plus the body. */
const { attackRange, attackHalfAngle: SWING_HALF, swingFrames: SWING_FRAMES } = PIT_RULES;
const ATTACK_REACH = attackRange + PLAYER_RADIUS;
/** A player's full health (`PLAYER_HP` in the room, `server/rooms/src/zone.rs`). */
const PLAYER_HP = 100;

const params = new URLSearchParams(location.search);
const wantsHabitat = host?.habitats ?? params.get('world') === 'habitats';
let exploring = wantsHabitat ? params.get('explore') !== '0' : params.get('explore') === '1';
let initialYaw = host ? undefined : arrivalBearing(params.get('toward'));
let habitats: FallbackHabitat | undefined;
let heading: ReturnType<typeof habitatHeading> | undefined;
const planting = params.get('plants') ?? undefined;
/** `?zone=` forces a room; otherwise you start where you last were (`/dev/mobpit/start`). */
const forcedZone = host?.zone ?? params.get('zone') ?? undefined;
const storedName = (() => {
	try {
		return localStorage.getItem('game-demos.name') ?? undefined;
	} catch {
		return undefined;
	}
})();
const name = params.get('name') ?? storedName;

const { api, pitApi, connection, hudOptions, join } = pitSession(name);
// `?old=1` simulates a client built before the next content update: it
// keeps its pack when the rooms move on, and only the entrance reloads it.
const pinContent = !host && params.has('old');
/** "Wake rooms in reach" (proximity wake), remembered per browser. */
const WAKE_KEY = 'game-demos.mobpit.wake';
const wakeInitial = (() => {
	try {
		return localStorage.getItem(WAKE_KEY) !== 'off';
	} catch {
		return true;
	}
})();
const pit = createMobPitClient({
	...connection,
	pinContent,
	wake: wakeInitial
});
const { client } = pit;

const canvas = document.getElementById('stage') as HTMLCanvasElement;
const stage = createStage(canvas, { half: HALF, background: '#120f14', lookStick: rightStick });
const { scene } = stage;
// Establish the habitat orbit before accepting camera input. Optional
// scenery can arrive after the player has already turned or zoomed.
const recovered = initialYaw ? undefined : recoveryCamera(location.hash);
if (recovered) {
	stage.camera.alpha = recovered.alpha;
	stage.camera.beta = recovered.beta;
	stage.camera.radius = recovered.radius;
	if (recovered.aim) stage.setView('first', recovered.aim);
} else if (wantsHabitat) {
	stage.camera.beta = 1.12;
	stage.camera.radius = 13.6;
}

// ---- weather and darkness (Boss Ripple's sky, now the borough's) ----
// The borough's weather lifts as its bosses fall (storm → rain → clearing →
// clear); within it, the fog thickens and the light dims the closer the room
// is to a boss room (`boss_distance`, the shared Rust room generator).
// The fog is linear and starts at the player, not at the camera: whatever the
// zoom (or first person), the ground around you stays readable and only the
// distance fades. `clearM` is how far past the player it stays clear, `fadeM`
// how much further until the fog is solid.
scene.fogMode = Scene.FOGMODE_LINEAR;
const lights = scene.lights.map((l) => ({ light: l, base: l.intensity }));
/** Fog and darkness of the current room: its borough's weather × closeness to a boss. */
function roomSky(): { clear: string; clearM: number; fadeM: number; light: number; near: number } {
	const here = parseRoom(pit.room() ?? DEFAULT_ZONE);
	const seed = pit.hello()?.seed ?? PIT_WORLD.defaultSeed;
	const distance = here !== undefined && pit.pures.loaded() ? pit.pures.pitRoom({ seed, x: here[0], y: here[1] }).bossDistance : 6;
	return roomSkyAt(weatherNow(), distance);
}
let fogClearM = SKY.storm!.clearM;
let fogFadeM = SKY.storm!.fadeM;
const water = new FallbackWater(scene, PIT_WORLD.waterLevel, HALF);
const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)');
const weatherOverride = () => habitats ? weatherPhases.indexOf(params.get('weather') ?? '') : -1;
const weatherNow = () => {
	const phase = weatherOverride();
	return phase >= 0 ? phase : pit.world()?.weather ?? 0;
};
function applySky(dtMs: number): void {
	const target = roomSky();
	const weather = weatherNow();
	const seed = pit.hello()?.seed;
	const sky = seed === undefined ? undefined : habitats?.sky;
	if (sky && seed !== undefined) sky.advance(seed, weather, Math.min(dtMs / 1000, 0.1), reducedMotion.matches);
	heading?.weather(weatherPhases[weather]!, weatherOverride() < 0);
	if (habitats?.sky) heading?.time(habitats.sky.hour);
	const atmospheric = habitats ? (['#85828a', '#a0a5af', '#b7c7cf', '#a4cbe4'][weather] ?? target.clear) : target.clear;
	const want = (sky ? Color4.FromColor3(sky.horizon) : Color4.FromHexString(`${atmospheric}ff`)).scale(1 - (habitats ? 0.12 : 0.25) * target.near);
	const k = 1 - Math.exp(-dtMs / 600);
	scene.clearColor = Color4.Lerp(scene.clearColor, new Color4(want.r, want.g, want.b, 1), k);
	scene.fogColor = new Color3(scene.clearColor.r, scene.clearColor.g, scene.clearColor.b);
	fogClearM += (target.clearM - fogClearM) * k;
	fogFadeM += (target.fadeM - fogFadeM) * k;
	// Measured from the camera, so offset by the camera's distance to the player.
	const toPlayer = stage.view() === 'first' ? 0 : stage.camera.radius;
	scene.fogStart = toPlayer + fogClearM;
	scene.fogEnd = scene.fogStart + fogFadeM;
	water.advance(dtMs, weather, habitats ? Math.max(0.85, target.light) : target.light,
		seed, habitats, reducedMotion.matches);
	const flash = !sky && weather === 0 && !reducedMotion.matches && Math.random() < 0.004 ? 1.8 : 1;
	for (const { light, base } of lights) {
		const direct = light.name === 'sun';
		const goal = sky
			? (direct ? sky.strength : sky.ambient) * Math.max(0.83, target.light)
			: base * (habitats ? 1.65 : 1) * target.light * flash;
		light.intensity += (goal - light.intensity) * Math.min(1, k * (flash > 1 || sky?.flash ? 20 : 1));
		if (sky) Color3.LerpToRef(light.diffuse, direct ? sky.direct : sky.fill, k, light.diffuse);
	}
	// The room's biome tints the light.
	const here = parseRoom(pit.room() ?? DEFAULT_ZONE);
	if (!sky && here !== undefined && pit.pures.loaded()) {
		const seed = pit.hello()?.seed ?? PIT_WORLD.defaultSeed;
		const tint = Color3.FromHexString(BIOME_LIGHT[pit.pures.pitRoom({ seed, x: here[0], y: here[1] }).biome] ?? '#ffffff');
		for (const { light } of lights) {
			const grade = habitats ? (light.name === 'sun' ? new Color3(1, 0.86, 0.67) : new Color3(0.75, 0.88, 1)) : tint;
			light.diffuse = Color3.Lerp(light.diffuse, grade, k);
		}
	}
	canvas.dataset.fog = `${fogClearM.toFixed(1)}/${fogFadeM.toFixed(1)}`;
}

const hud = new Hud({
	title: 'Mob Pit',
	hint: host ? undefined : 'WASD move · Space attack · Shift guard · R / click laser · Z blast · Shift + X tunnel · Shift + Z demolish · E dash · Q jump (over a slam, onto ramps) · V first person · C lag compensation · walk through a doorway to the next room · N wake rooms in reach · O debug overlay · P prediction · G server ghost. Controller: left stick move · right stick look · X / RB attack · RT laser · L3 blast · LT + L3 tunnel · B / LB dash · A jump · R3 first person · View lag compensation. Rooms run on celld; kills are durable facts.',
	client,
	...hudOptions
});
let debug = host || wantsHabitat ? params.has('debug') && params.get('debug') !== '0' : params.get('debug') !== '0';
hud.toggle('Debug overlay (celld node per room)', debug, (on) => {
	debug = on;
	if (habitats && !host) {
		document.body.classList.toggle('habitat-play', !on);
		document.body.classList.remove('habitat-hidden');
		heading?.compass.setAttribute('aria-expanded', String(on));
		if (on && document.pointerLockElement) document.exitPointerLock();
	}
}, 'o');
const debugToggle = hud.root.querySelector<HTMLInputElement>('.toggle input');
hud.toggle('Client prediction', true, (on) => client.setPredictionEnabled(on), 'p');
hud.toggle('First-person view (click to look, R / click / RT fires)', stage.view() === 'first', (on) => stage.setView(on ? 'first' : 'third'), 'v', PAD.r3);
hud.toggle('Lag compensation (ranged)', true, (on) => (compensated = on), 'c', PAD.view);
hud.toggle('Explore quietly until I attack', exploring, (on) => {
	exploring = on;
	const url = new URL(location.href);
	url.searchParams.set('explore', on ? '1' : '0');
	history.replaceState(history.state, '', url);
});
let ghostOn = !wantsHabitat;
hud.toggle('Server ghost', ghostOn, (on) => (ghostOn = on), 'g');
let cullOn = true;
hud.toggle('Skip off-screen entities', true, (on) => (cullOn = on), 'k');
let lodOn = true;
hud.toggle('Level of detail (props and mobs)', true, (on) => (lodOn = on), 'l');
hud.toggle(
	'Wake rooms in reach (doorway neighbours you walk up to)',
	wakeInitial,
	(on) => {
		pit.setWakeRooms(on);
		try {
			localStorage.setItem(WAKE_KEY, on ? 'on' : 'off');
		} catch {
			// Not remembered (private mode); still applied.
		}
	},
	'n'
);
let corrections = 0;
let lastCorrection = 0;
client.on('correction', (c) => {
	corrections += 1;
	lastCorrection = Math.hypot(c.errors.x ?? 0, c.errors.y ?? 0);
});

const panels = createMobPitPanels({
	pit, api, pitApi, hud, pinContent, params, debug: () => debug,
	compact: () => Boolean(habitats) && !host && !debug,
	heading: (name, x, y) => heading?.room(name, x, y),
	popup
});
const { boards, rooms } = panels;

// ---- materials and templates ----
const mats = {
	me: material(scene, 'me', '#6cc4ff'),
	other: material(scene, 'other', '#f2a65a'),
	dead: material(scene, 'dead', '#555555', 0.4),
	pillar: material(scene, 'pillar', '#5d5566'),
	blade: material(scene, 'blade', '#e8eef7'),
	swing: material(scene, 'swing', '#4da3ff', 0.3),
	hpBack: material(scene, 'hp-back', '#1b1b1b'),
	hpFill: material(scene, 'hp-fill', '#e04848'),
	playerHpFill: material(scene, 'player-hp-fill', '#4caf50'),
	tele: material(scene, 'tele', '#ff3b3b', 0.25),
	teleFill: material(scene, 'tele-fill', '#ff3b3b', 0.45),
	ghost: material(scene, 'ghost', '#ffffff', 0.25)
};
mats.ghost.wireframe = true;
for (const m of [mats.swing, mats.tele, mats.teleFill, mats.hpFill, mats.playerHpFill]) m.emissiveColor = m.diffuseColor.clone();
// Both attack indicators follow the floor. Offset both faces to avoid z-fighting.
for (const m of [mats.swing, mats.tele, mats.teleFill]) {
	m.backFaceCulling = false;
	m.zOffset = -2;
}
mats.blade.emissiveColor = new Color3(0.6, 0.6, 0.7);
const tierMats = new Map<number, StandardMaterial>();
for (const [tier, t] of Object.entries(TIERS)) tierMats.set(Number(tier), material(scene, `mob-${tier}`, t.color));
// The content pack this client runs tints the mobs (its own pack: an old
// client keeps drawing the old one).
let tintedFor: string | undefined;
function tintMobs(pack: ContentPack): void {
	if (tintedFor === pack.version) return;
	tintedFor = pack.version;
	const tint = Color3.FromHexString(`#${pack.tint.toString(16).padStart(6, '0')}`);
	for (const [tier, t] of Object.entries(TIERS)) {
		const base = Color3.FromHexString(t.color);
		tierMats.get(Number(tier))!.diffuseColor = pack.tint === 0 ? base : Color3.Lerp(base, tint, 0.6);
	}
}

// ---- the world: rooms at fixed places, floating origin at your room ----
// The stage's single floor and walls give way to one chunk per room.
for (const mesh of [...scene.meshes]) if (mesh.name === 'floor' || mesh.name === 'wall') mesh.dispose();
type Room = readonly [number, number];
let origin: Room = parseRoom(forcedZone ?? DEFAULT_ZONE) ?? [0, 0];

/** Scene position of a room-local point of room `room`. */
function place(room: Room, x: number, y: number, height = 0): Vector3 {
	return new Vector3((room[0] - origin[0]) * ROOM_SIZE + x, height, (room[1] - origin[1]) * ROOM_SIZE + y);
}

/** Scene position of a room-local point of zone `zoneId` (the origin room if it is not a room). */
function placeIn(zoneId: string, x: number, y: number, height = 0): Vector3 {
	return place(parseRoom(zoneId) ?? origin, x, y, height);
}

// ---- level of detail ----
// Round props and the bigger mobs come in three levels (`lodTemplates` /
// `applyLod` in `@hops-ops/distributed-game-babylon`). The HUD counts how
// many objects sat in each level this frame.
const lodCounts = [0, 0, 0];
function noteLod(lod: Lod, eye: Vector3): void {
	const want = applyLod(lod, eye, { enabled: lodOn });
	lodCounts[want] = (lodCounts[want] ?? 0) + 1;
}

/** Room templates, instanced per room: floor per biome, wall segment, doorway gate, pillar. */
const templates = (() => {
	const px = 1024;
	const texture = new DynamicTexture('room-grid', { width: px, height: px }, scene, true);
	const ctx = texture.getContext() as CanvasRenderingContext2D;
	ctx.fillStyle = '#ffffff';
	ctx.fillRect(0, 0, px, px);
	const lines = HALF * 2;
	for (let i = 0; i <= lines; i += 1) {
		const p = (i / lines) * px;
		ctx.strokeStyle = i % 5 === 0 ? '#9aa0aa' : '#c8ccd2';
		ctx.lineWidth = i % 5 === 0 ? 3 : 1.5;
		ctx.beginPath();
		ctx.moveTo(p, 0);
		ctx.lineTo(p, px);
		ctx.moveTo(0, p);
		ctx.lineTo(px, p);
		ctx.stroke();
	}
	texture.update();
	const floors = BIOME_COLOR.map((color, biome) => {
		const m = material(scene, `floor-${biome}`, color);
		m.diffuseTexture = texture;
		m.diffuseColor = Color3.FromHexString(color).scale(0.42);
		m.specularColor = Color3.Black();
		const ground = CreateGround(`floor-${biome}`, { width: HALF * 2, height: HALF * 2 }, scene);
		ground.material = m;
		ground.isPickable = false;
		ground.setEnabled(false);
		return ground;
	});
	const wallMat = material(scene, 'room-wall', '#4b5668');
	const wall = CreateBox('room-wall', { size: 1 }, scene);
	wall.material = wallMat;
	wall.isPickable = false;
	wall.setEnabled(false);
	const doorMat = material(scene, 'door', '#4dd0e1', 0.55);
	doorMat.emissiveColor = Color3.FromHexString('#4dd0e1');
	const gate = CreateBox('door', { width: PIT_WORLD.doorHalf * 2, depth: MARKER_DEPTH, height: MARKER_HEIGHT }, scene);
	gate.material = doorMat;
	gate.isPickable = false;
	gate.setEnabled(false);
	// Columns, boulders and trees have three levels of detail (LOD_DETAIL).
	const pillar = lodTemplates('room-pillar', mats.pillar, (name, l) =>
		CreateCylinder(name, { diameter: 1, height: 2.4, tessellation: [40, 12, 4][l] }, scene)
	);
	// Obstacle looks of the seeded layouts: 0 column · 1 boulder · 2 tree · 3 crystal.
	const boulder = lodTemplates('room-boulder', material(scene, 'boulder', '#6e6a62'), (name, l) =>
		CreateSphere(name, { diameter: 1, segments: [16, 8, 4][l] }, scene)
	);
	const tree = lodTemplates('room-tree', material(scene, 'tree', '#2f6b3a'), (name, l) =>
		CreateCylinder(name, { diameterTop: 0, diameterBottom: 1.6, height: 3.2, tessellation: [40, 12, 4][l] }, scene)
	);
	const crystalMat = material(scene, 'crystal', '#7fe3ff', 0.85);
	crystalMat.emissiveColor = Color3.FromHexString('#2a6f88');
	const crystal = CreateBox('room-crystal', { size: 1 }, scene);
	crystal.material = crystalMat;
	crystal.isPickable = false;
	crystal.setEnabled(false);
	// Walls take the biome's tone.
	const walls = BIOME_COLOR.map((color, biome) => {
		const w = wall.clone(`room-wall-${biome}`);
		w.material = material(scene, `room-wall-${biome}`, Color3.FromHexString(color).scale(0.55).toHexString());
		w.setEnabled(false);
		return w;
	});
	// Ramps: stone you can walk up; rust-red where it is too steep (over
	// about 45°, `walkable` in the room) and you slide off.
	const rampMats = {
		walk: material(scene, 'ramp-walk', '#9a9384'),
		steep: material(scene, 'ramp-steep', '#b5653b')
	};
	for (const m of Object.values(rampMats)) {
		m.backFaceCulling = false;
		m.specularColor = Color3.Black();
	}
	// Terrain-matched, vertex-colored rock faces share one material.
	const shaftMat = material(scene, 'room-hole', '#ffffff');
	shaftMat.specularColor = Color3.Black();
	// Platforms: boxes to jump onto; stepping stones are columns rising out of a hole.
	const platform = CreateBox('room-platform', { size: 1 }, scene);
	platform.material = material(scene, 'room-platform', '#8c7f6a');
	platform.isPickable = false;
	platform.setEnabled(false);
	return { floors, wall, walls, gate, pillar, boulder, tree, crystal, rampMats, shaftMat, platform };
})();

/** Each built room's terrain, for standing mobs on it. */
const terrains = new Map<string, RoomTerrain>();

/** Terrain height on the authoritative triangle at room-local `(x, y)` (0 off the terrain or over a hole). */
function groundAt(zoneId: string, x: number, y: number, fallback = 0): number {
	const terrain = terrains.get(zoneId);
	return terrain ? surveyPoint(terrain, x, y)?.height ?? fallback : fallback;
}

/** A doorway marker needs dry, level support along both edges of its
 * footprint. A channel cut across either room removes that support. */
function landing(zone: string, horizontal: boolean, side: number) {
	const survey = terrains.get(zone);
	if (!survey) return 0;
	const steps = Math.ceil(PIT_WORLD.doorHalf * 4 / survey.cell);
	let low = Infinity, high = -Infinity;
	for (const at of [side * HALF, side * (HALF - MARKER_DEPTH)]) {
		for (let i = 0; i <= steps; i++) {
			const along = -PIT_WORLD.doorHalf + 2 * PIT_WORLD.doorHalf * i / steps;
			const h = horizontal ? groundAt(zone, along, at, NaN) : groundAt(zone, at, along, NaN);
			if (!Number.isFinite(h) || h <= PIT_WORLD.waterLevel + 0.015) return undefined;
			low = Math.min(low, h);
			high = Math.max(high, h);
			if (high - low > MARKER_HEIGHT) return undefined;
		}
	}
	return low;
}

/** One ramp of a room as a wedge mesh (room-local, scene axes: x, up, y). */
function rampMesh(name: string, r: Ramp): Mesh {
	// Corner heights: 0 on the low edge, `height` on the high one.
	const corners: [number, number][] = [
		[r.x0, r.y0],
		[r.x1, r.y0],
		[r.x1, r.y1],
		[r.x0, r.y1]
	];
	const top = ([x, y]: [number, number]) => {
		const high = r.uphill === 0 ? x === r.x1 : r.uphill === 1 ? x === r.x0 : r.uphill === 2 ? y === r.y1 : y === r.y0;
		return high ? r.height : 0;
	};
	const positions: number[] = [];
	const indices: number[] = [];
	const quad = (a: number[], b: number[], c: number[], d: number[]) => {
		const base = positions.length / 3;
		positions.push(...a, ...b, ...c, ...d);
		indices.push(base, base + 1, base + 2, base, base + 2, base + 3);
	};
	const up = corners.map((c) => [c[0], top(c), c[1]]);
	const down = corners.map((c) => [c[0], 0, c[1]]);
	quad(up[0]!, up[1]!, up[2]!, up[3]!);
	for (let i = 0; i < 4; i += 1) {
		const j = (i + 1) % 4;
		quad(down[i]!, down[j]!, up[j]!, up[i]!);
	}
	const data = new VertexData();
	data.positions = positions;
	data.indices = indices;
	const normals: number[] = [];
	VertexData.ComputeNormals(positions, indices, normals);
	data.normals = normals;
	const mesh = new Mesh(name, scene);
	data.applyToMesh(mesh);
	mesh.material = r.degrees <= 45 ? templates.rampMats.walk : templates.rampMats.steep;
	mesh.isPickable = false;
	return mesh;
}

type CityPart = { member: number; instance: ReturnType<Mesh['createInstance']> };
let toldCity: string | undefined;
type Chunk = {
	city: CityPart[];
	damage?: Uint8Array;
	room: Room;
	node: TransformNode;
	grid: TransformNode;
	gates: (() => void)[];
	ground?: FallbackGround;
	dressing?: HabitatDressing;
	near?: boolean;
	failed?: boolean;
	biome: number | undefined;
	seed: number;
	lods: Lod[];
};
const chunks = new Map<string, Chunk>();
scene.onDisposeObservable.addOnce(() => {
	for (const chunk of chunks.values()) chunk.dressing?.dispose();
	chunks.clear();
});
const rock = exposedRock(scene);
const burst = blastDebris(scene);
const setTunnelFocus = tunnelCamera(stage.camera, pit.pures.tunnelView, clearTunnelSight);
panels.setSurvey(() => JSON.stringify([...chunks.values()].flatMap(c => c.ground?.altered ? [c.ground.chart()] : [])));
let earthRevision = 0;
const earthView: EarthView = {
	observePools(seed, x, y, pools) {
		const chunk = chunks.get(roomZone(x, y));
		if (!chunk?.ground || chunk.seed !== seed) return false;
		chunk.ground.wet(pools);
		return true;
	},
	observeEarth(seed, x, y, cuts, pools) {
		const id = roomZone(x, y);
		const chunk = chunks.get(id);
		if (!chunk?.ground || chunk.seed !== seed || !pit.pures.loaded()) return false;
		if (!cuts.length && !chunk.ground.cuts) {
			chunk.ground.wet(pools);
			return true;
		}
		const report = { seed, x, y, cuts };
		const initial = pit.pures.surveyEarth({ report, first: 0 });
		const survey = { ...initial, roofs: [...initial.roofs] };
		for (let first = survey.next; first; ) {
			const page = pit.pures.surveyEarth({ report, first });
			survey.roofs.push(...page.roofs);
			first = page.next;
		}
		if (chunk.ground.recut(cuts, survey, pools)) {
			earthRevision++;
			terrains.set(id, chunk.ground.bed);
			for (const refresh of chunk.gates) refresh();
			try {
				chunk.dressing?.recut(cuts);
			} catch {
				// Keep the new floor playable even if an older optional
				// habitat artifact cannot patch its static batches.
				chunk.dressing?.dispose();
				chunk.dressing = undefined;
				chunk.failed = true;
				chunk.grid.setEnabled(true);
			}
		}
		return true;
	},
	blast(rx, ry, x, y, z, size) {
		if (reducedMotion.matches) return;
		const chunk = chunks.get(roomZone(rx, ry));
		if (chunk?.ground) burst(chunk.node, chunk.ground, x, y, z, size);
		const d = Vector3.Distance(place([rx, ry], x, y, z), stage.camera.target);
		trauma.add(0.52 * Math.max(0, 1 - d / (14 * size)));
	}
};
pit.on('blast', ({ x, y, z, size }, zone) => {
	const room = parseRoom(zone);
	if (room) pit.earth?.blast(earthView, room[0], room[1], x, y, z, size);
});
// The fallback has no interpolated grenade tracks. Use the authoritative
// burst once, then let the normal draw queue apply the crater before flying debris.
pit.on('thrown', ({ what, kind, x, y, z }, zone) => {
	if (what !== BURST || kind === SMOKE) return;
	const room = parseRoom(zone);
	if (room) pit.earth?.blast(earthView, room[0], room[1], x, y, z, 1);
});
const preparation = prepareRooms(ROOM_VIEW);
scene.onDisposeObservable.addOnce(preparation.dispose);

/** One room's static geometry under a node at the room's centre. */
function createChunk(room: Room): Chunk {
	const key = roomZone(room[0], room[1]);
	const node = new TransformNode(`room-${key}`, scene);
	const grid = new TransformNode(`${key}-grid`, scene);
	grid.parent = node;
	const city: CityPart[] = [];
	let ground: FallbackGround | undefined;
	const seed = pit.hello()?.seed ?? PIT_WORLD.defaultSeed;
	const at = { seed, x: room[0], y: room[1] };
	const prepared = pit.pures.loaded() ? preparation.take(at) : undefined;
	const layout = prepared?.layout ?? (pit.pures.loaded() ? pit.pures.pitRoom(at) : undefined);
	const biome = layout?.biome;
	const addAt = (mesh: Mesh, name: string, x: number, y: number, height: number, turn = 0) => {
		const instance = mesh.createInstance(`${key}-${name}`);
		instance.parent = grid;
		instance.position.set(x, height, y);
		instance.rotation.y = turn;
		instance.isPickable = false;
		return instance;
	};
	const add = addAt;
	if (layout !== undefined && biome !== undefined) {
		const terrain = prepared?.terrain ?? pit.pures.terrain(at);
		terrains.set(key, terrain);
		ground = new FallbackGround(key, room, node, terrain, templates.floors[biome]?.material ?? null, rock.material, water);
		if (layout.holes.length) {
			const { positions, indices, colors } = trenchShafts(terrain, layout.holes);
			const data = new VertexData();
			data.positions = positions;
			data.indices = indices;
			data.colors = colors;
			const normals: number[] = [];
			VertexData.ComputeNormals(positions, indices, normals);
			data.normals = normals;
			const shaft = new Mesh(`${key}-holes`, scene);
			data.applyToMesh(shaft);
			shaft.material = templates.shaftMat;
			shaft.isPickable = false;
			shaft.parent = grid;
		}
		for (const [i, p] of layout.city.entries()) {
			const part = add(templates.platform, `city-${i}`, (p.x0 + p.x1) / 2, (p.y0 + p.y1) / 2, (p.base + p.top) / 2);
			part.scaling.set(p.x1 - p.x0, p.top - p.base, p.y1 - p.y0);
			city.push({ member: p.member, instance: part });
		}
		// Platforms; a stepping stone (height 0) is a column from the bottom of its hole up to the floor.
		layout.platforms.forEach((p, i) => {
			const bottom = p.height > 0 ? 0 : -4;
			const top = p.height > 0 ? p.height : 0;
			const instance = add(templates.platform, `platform-${i}`, (p.x0 + p.x1) / 2, (p.y0 + p.y1) / 2, (bottom + top) / 2);
			instance.scaling.set(p.x1 - p.x0, top - bottom, p.y1 - p.y0);
		});
	} else {
		terrains.delete(key);
		add(templates.floors[biome ?? 0]!, 'floor', 0, 0, 0);
	}
	const wall = templates.walls[biome ?? 0] ?? templates.wall;
	const open = layout?.open ?? 0;
	for (const piece of roomWallPieces(open)) {
		const instance = add(wall, piece.name, piece.x, piece.y, PIT_WORLD.waterLevel + WALL_H / 2);
		instance.scaling.set(piece.width, WALL_H, piece.depth);
	}
	const gates: Chunk['gates'] = [];
	for (const side of [-1, 1]) {
		const openH = (open & (side > 0 ? 4 : 8)) !== 0;
		const openV = (open & (side > 0 ? 1 : 2)) !== 0;
		// A marker lies on the dry landing. Where the surveyed inlet is
		// submerged or uneven, the water/terrain already delineates the passage.
		const gate = (horizontal: boolean) => {
			const at = side * (HALF - MARKER_DEPTH / 2);
			let marker: ReturnType<Mesh['createInstance']> | undefined;
			const refresh = () => {
				const floor = landing(key, horizontal, side);
				if (floor === undefined) {
					marker?.dispose();
					marker = undefined;
				} else if (marker) {
					marker.position.y = floor + MARKER_HEIGHT / 2;
				} else {
					marker = add(templates.gate, `door-${horizontal ? 'h' : 'v'}${side}`,
						horizontal ? 0 : at, horizontal ? at : 0, floor + MARKER_HEIGHT / 2, horizontal ? 0 : Math.PI / 2);
				}
			};
			refresh();
			gates.push(refresh);
		};
		if (!openH) gate(true);
		if (!openV) gate(false);
	}
	const lods: Lod[] = [];
	// The room's seeded obstacles (what the step collides with).
	const obstacles = layout?.obstacles ?? PILLARS.map((p) => ({ ...p, look: 0 }));
	obstacles.forEach(({ x, y, r, look }, i) => {
		// Each stands on the level patch the terrain leaves it (on a hill, not in it).
		const base = groundAt(key, x, y);
		const add = (mesh: Mesh, name: string, x: number, y: number, height: number) => addAt(mesh, name, x, y, base + height);
		// A three-level prop: a node at its place, its levels under it.
		const addLod = (levels: readonly Mesh[], name: string, x: number, y: number, height: number) => {
			const prop = new TransformNode(`${key}-${name}`, scene);
			prop.parent = grid;
			prop.position.set(x, base + height, y);
			lods.push(lodOf(prop, levels));
			return prop;
		};
		if (look === 1) {
			const instance = addLod(templates.boulder, `obstacle-${i}`, x, y, r * 0.55);
			instance.scaling.set(r * 2, r * 1.3, r * 2);
		} else if (look === 2) {
			const instance = addLod(templates.tree, `obstacle-${i}`, x, y, 1.6);
			instance.scaling.set(r * 1.25, 1, r * 1.25);
		} else if (look === 3) {
			const instance = add(templates.crystal, `obstacle-${i}`, x, y, r);
			instance.scaling.set(r * 1.4, r * 2, r * 1.4);
			instance.rotation.y = 0.6;
		} else {
			const instance = addLod(templates.pillar, `pillar-${i}`, x, y, 1.2);
			instance.scaling.set(r * 2, 1, r * 2);
		}
	});
	// Its sloped ramps (what the step walks on and the laser bounces off).
	const ramps = layout?.ramps ?? [];
	ramps.forEach((r, i) => {
		rampMesh(`${key}-ramp-${i}`, r).parent = grid;
	});
	return { room, node, grid, gates, ground, biome, seed, lods, city };
}

/** Keep the rooms within `ROOM_VIEW` of the origin built and placed. */
function syncChunks(): void {
	const wanted = new Set<string>();
	for (let dy = -ROOM_VIEW; dy <= ROOM_VIEW; dy += 1) {
		for (let dx = -ROOM_VIEW; dx <= ROOM_VIEW; dx += 1) {
			const room: Room = [origin[0] + dx, origin[1] + dy];
			const key = roomZone(room[0], room[1]);
			wanted.add(key);
			const chunk = chunks.get(key);
			// Built before the world module loaded or the seed was known: rebuild.
			const seed = pit.hello()?.seed ?? PIT_WORLD.defaultSeed;
			if (chunk !== undefined && chunk.seed === seed && (chunk.biome !== undefined || !pit.pures.loaded())) continue;
			chunk?.dressing?.dispose();
			chunk?.node.dispose();
			chunks.set(key, createChunk(room));
		}
	}
	for (const [key, chunk] of chunks) {
		if (!wanted.has(key)) {
			chunk.dressing?.dispose();
			chunk.node.dispose();
			chunks.delete(key);
			terrains.delete(key);
			continue;
		}
		chunk.node.position.copyFrom(place(chunk.room, 0, 0));
	}
	// Claim the old predictions above before switching to the next target.
	const hello = pit.hello();
	if (hello && pit.pures.loaded()) {
		const at = { seed: hello.seed, x: origin[0], y: origin[1] };
		preparation.predict(at);
	}
}

/** A small set of nearest habitat rooms owns detailed native batches. The
 * ordinary terrain and low-LOD grid props remain the fallback beyond it. */
function updateHabitats(player: Vector3, dtMs: number): void {
	if (!habitats) return;
	const distance = (chunk: Chunk) => Math.hypot(
		Math.max(0, Math.abs(chunk.node.position.x - player.x) - HALF),
		Math.max(0, Math.abs(chunk.node.position.z - player.z) - HALF)
	);
	const local = (chunk: Chunk) => chunk.room[0] === origin[0] && chunk.room[1] === origin[1];
	const candidates = [...chunks.values()].filter((chunk) => chunk.ground && distance(chunk) <= (chunk.dressing ? 38 : 28));
	candidates.sort((a, b) => Number(local(b)) - Number(local(a)) || distance(a) - distance(b));
	const selected = new Set(candidates.slice(0, 5));
	for (const chunk of chunks.values()) if (chunk.dressing && !selected.has(chunk)) {
		chunk.dressing.dispose();
		chunk.dressing = undefined;
		chunk.near = undefined;
		chunk.grid.setEnabled(true);
	}
	// One bounded native build/upload per frame. Prioritize the physical room
	// over its visible neighbors, and upgrade its cover once upon entry.
	const next = [...selected].find((chunk) => !chunk.failed && (!chunk.dressing || local(chunk) !== chunk.near));
	if (next?.ground) {
		const near = local(next);
		try {
			const built = habitats.room(roomZone(next.room[0], next.room[1]), next.seed, next.room, next.node, next.ground, near, planting);
			if (built) {
				next.dressing?.dispose();
				next.dressing = built;
				next.near = near;
				next.grid.setEnabled(false);
			} else {
				next.failed = true;
			}
		} catch {
			// A failed upload never blocks the playable Babylon room.
			next.failed = true;
			next.grid.setEnabled(!next.dressing);
		}
	}
	habitats.advance(dtMs, player, [...chunks.values()].flatMap(chunk => chunk.dressing ? [chunk.dressing] : []), roomSky().light);
}

/** Re-centre on `to` without a visible move: the camera shifts with the world. */
function moveOrigin(to: Room): void {
	if (to[0] === origin[0] && to[1] === origin[1]) return;
	const shift = new Vector3((to[0] - origin[0]) * ROOM_SIZE, 0, (to[1] - origin[1]) * ROOM_SIZE);
	origin = to;
	stage.camera.setTarget(stage.camera.target.subtract(shift), false, false, true);
	syncChunks();
}
syncChunks();
pit.pures.ready.then(syncChunks, () => undefined);
pit.on('hello', () => syncChunks());

// Doorway labels of your room: anchors at its doors (the origin room, so
// they never move), named after the room behind each.
const DOORS: { dx: number; dy: number }[] = [
	{ dx: 1, dy: 0 },
	{ dx: -1, dy: 0 },
	{ dx: 0, dy: 1 },
	{ dx: 0, dy: -1 }
];
const doorAnchors = DOORS.map(({ dx, dy }, i) => {
	const anchor = CreateBox(`door-anchor-${i}`, { size: 0.01 }, scene);
	anchor.isVisible = false;
	anchor.isPickable = false;
	anchor.position.set(dx * HALF, 0.1, dy * HALF);
	return anchor;
});
let shownRoom = '';
let shownSeed: number | undefined;

function showRoom(zone: string): void {
	const at = parseRoom(zone);
	if (at === undefined) return;
	if (zone !== shownRoom) {
		shownRoom = zone;
		shownSeed = undefined;
		DOORS.forEach(({ dx, dy }, i) => {
			stage.labels.set(`door-${i}`, doorAnchors[i]!, `→ ${roomZone(at[0] + dx, at[1] + dy)}`, 0.6, 'door');
		});
	}
	const seed = pit.hello()?.seed ?? PIT_WORLD.defaultSeed;
	if (pit.pures.loaded() && seed !== shownSeed) {
		const room = pit.pures.pitRoom({ seed, x: at[0], y: at[1] });
		shownSeed = seed;
		hud.row('Room', `${zone} · ${PIT_WORLD.biomes[room.biome] ?? '?'} · ${PATTERNS[room.pattern] ?? '?'} · danger ${room.danger} · ${room.mobs.length} mobs${room.boss ? ' · BOSS ROOM' : ''}`);
	}
}

// ---- network panel: server ghost and interest ring ----
const ghost = CreateCapsule('ghost', { radius: PLAYER_RADIUS, height: 1.8 }, scene);
ghost.material = mats.ghost;
ghost.isPickable = false;
ghost.setEnabled(false);
/** Unit ring scaled to the room's interest radius (`hello.viewRadius`). */
const interestRing = createRing(scene, 1, '#6cc4ff');
interestRing.isPickable = false;
interestRing.setEnabled(false);

type HpBar = { hpBack: Mesh; hpFill: Mesh; /** The fill drawn (eases to the health). */ hpShown: number };
/** `culled`: off screen, every mesh disabled and nothing updated. */
type Culled = {
	culled: boolean;
	/** Health share last frame (a drop is a hit); NaN until seen. */
	lastHp: number;
	/** Hit stop: drawn frozen until then (performance.now ms). */
	stopUntil: number;
};
type PlayerVisual = { kind: 'player'; body: Mesh; blade: Mesh; arc: CombatMarker; nose: Mesh } & HpBar & Culled;
/**
 * `edge`: last seen near its room's side (it may be crossing); `slide`: it
 * just came across from the room next door and glides from where its old
 * room last drew it.
 */
type MobVisual = {
	kind: 'mob';
	/** A mesh, or (the round tiers) a node over its levels of detail. */
	body: TransformNode;
	lod?: Lod;
	ring: CombatMarker;
	fill: CombatMarker;
	tier: number;
	edge: boolean;
	slide?: { from: Vector3; start: number };
	/** The floor its slam warning lies on (fetched when a windup starts there). */
	area?: MarkerSample;
} & HpBar &
	Culled;
type Visual = PlayerVisual | MobVisual;

function groundContact(visual: Visual): void {
	if (!earthRevision || !visual.body.isEnabled()) return;
	if (visual.kind === 'mob') {
		const height = PIT_RULES.mobHeights[visual.tier] ?? 0.9;
		rock.stand(visual.body.position, height / 2, TIERS[visual.tier]?.radius ?? 0.5);
	} else rock.stand(visual.body.position, 0.9, PLAYER_RADIUS);
}
const visuals = new Map<string, Visual>();

/** The fitted camera can end up just behind another body. Make that
 * body translucent for this draw only, keeping its attack warning. */
function clearTunnelSight(eye: Vector3, target: Vector3) {
	const line = target.subtract(eye);
	const length = line.lengthSquared();
	const faded = new Map<Mesh, number>();
	const fade = (m: Mesh) => {
		faded.set(m, m.visibility);
		m.visibility = 0.16;
	};
	for (const v of visuals.values()) {
		if (v === myVisual || !v.body.isEnabled()) continue;
		const delta = v.body.position.subtract(eye);
		const t = Vector3.Dot(delta, line) / length;
		if (!(t > -0.15 && t < 0.94)) continue;
		const size = v.kind === 'mob' ? TIERS[v.tier]?.radius ?? 0.5 : PLAYER_RADIUS;
		if (delta.subtract(line.scale(t)).lengthSquared() > (size + 0.38) ** 2) continue;
		if (v.body instanceof Mesh) fade(v.body);
		for (const child of v.body.getChildMeshes()) if (child instanceof Mesh) fade(child);
		fade(v.hpBack);
		fade(v.hpFill);
		if (v.kind === 'player') { fade(v.blade); fade(v.nose); }
	}
	return () => { for (const [m, visibility] of faded) m.visibility = visibility; };
}

type MarkerSample = {
	zone: string; x: number; y: number; feet: number; radius: number;
	seed: number; loaded: boolean; revision: number; heights: readonly number[];
};

/** The feet choose the level at a tunnel. Even a stationary attacker
 * needs a new sample when a blast changes the ground beside them. */
function markerSample(old: MarkerSample | undefined, zone: string, x: number, y: number,
	feet: number, radius: number, mobHeight = 0): MarkerSample {
	const seed = pit.hello()?.seed ?? PIT_WORLD.defaultSeed;
	const loaded = pit.pures.loaded();
	if (old && old.zone === zone && old.seed === seed && old.loaded === loaded &&
		old.revision === earthRevision && old.radius === radius &&
		Math.abs(feet - old.feet) < 0.05 && Math.hypot(x - old.x, y - old.y) < 0.04) return old;
	const room = parseRoom(zone);
	const rings = mobHeight ? SLAM_RINGS : STRIKE_RINGS;
	const segments = mobHeight ? SLAM_SEGMENTS : STRIKE_SAMPLES;
	const heights = room && loaded
		? pit.pures.markerPatch({ patch: { seed, roomX: room[0], roomY: room[1], x, y, radius, rings, segments }, feet, mobHeight })
		: new Array<number>(1 + rings * segments).fill(groundAt(zone, x, y));
	return { zone, x, y, feet, radius, seed, loaded, revision: earthRevision, heights };
}

class CombatMarker extends Mesh {
	readonly #points: Float32Array;
	readonly #faces: number[];
	#sample?: MarkerSample;
	#value = NaN;

	constructor(id: string, mat: StandardMaterial, shape: 'slam' | 'swing') {
		super(id, scene);
		const swing = shape === 'swing';
		this.#points = new Float32Array((swing ? STRIKE_VERTICES : SLAM_VERTICES) * 3);
		this.#faces = new Array<number>(swing ? STRIKE_INDEX_COUNT : SLAM_INDEX_COUNT).fill(0);
		const data = new VertexData();
		data.positions = this.#points;
		data.normals = Array.from({ length: this.#points.length }, (_, i) => i % 3 === 1 ? 1 : 0);
		data.indices = this.#faces;
		data.applyToMesh(this, true);
		this.material = mat;
		this.isPickable = false;
		this.alwaysSelectAsActiveMesh = true;
	}

	#update(sample: MarkerSample, value: number) {
		this.#sample = sample;
		this.#value = value;
		this.updateVerticesData('position', this.#points);
		this.updateIndices(this.#faces);
	}

	swing(zone: string, x: number, y: number, feet: number, face: number) {
		const sample = markerSample(this.#sample, zone, x, y, feet, ATTACK_REACH);
		if (sample !== this.#sample || face !== this.#value) {
			strikeSurface(this.#points, this.#faces, sample.heights, sample.radius, face, SWING_HALF, feet);
			this.#update(sample, face);
		}
		this.position.copyFrom(place(parseRoom(zone) ?? origin, sample.x, sample.y, 0));
	}

	slam(sample: MarkerSample, scale: number) {
		if (sample === this.#sample && scale === this.#value) return;
		slamSurface(this.#points, this.#faces, sample.heights, sample.radius, scale);
		this.#update(sample, scale);
	}
}

function createPlayer(entity: RenderedEntity, mine: boolean): PlayerVisual {
	const body = CreateCapsule(entity.key, { radius: PLAYER_RADIUS, height: 1.8 }, scene);
	body.material = mine ? mats.me : mats.other;
	const nose = CreateBox(`${entity.key}-nose`, { width: 0.35, height: 0.15, depth: 0.2 }, scene);
	nose.material = mats.blade;
	const nativeBlade = habitats?.sword(`${entity.key}-blade`);
	const blade = nativeBlade ?? CreateBox(`${entity.key}-blade`, { width: 1.6, height: 0.08, depth: 0.14 }, scene);
	if (!nativeBlade) blade.material = mats.blade;
	// Swing wedge: the server's cone draped over the floor and water.
	const arc = new CombatMarker(`${entity.key}-arc`, mats.swing, 'swing');
	return { kind: 'player', body, blade, arc, nose, culled: false, lastHp: Number.NaN, stopUntil: 0, ...hpBar(entity.key, mats.playerHpFill) };
}

/** Three-level bodies of the round tiers (3: a spike, 4: the boss), made on first use. */
const mobLods = new Map<number, Mesh[]>();
function mobLodTemplates(tier: number): Mesh[] | undefined {
	if (tier !== 3 && tier !== 4) return undefined;
	let levels = mobLods.get(tier);
	if (levels === undefined) {
		const t = TIERS[tier]!;
		const top = tier === 4 ? t.radius * 0.8 : 0;
		const height = tier === 4 ? 2.8 : 2;
		levels = lodTemplates(`mob-tier${tier}`, tierMats.get(tier) ?? mats.other, (name, l) =>
			CreateCylinder(name, { diameterTop: top, diameterBottom: t.radius * 2, height, tessellation: [40, 12, 4][l] }, scene)
		);
		mobLods.set(tier, levels);
	}
	return levels;
}

function createMob(entity: RenderedEntity): MobVisual {
	const tier = mobFields(entity).tier || 1;
	const t = TIERS[tier] ?? TIERS[1]!;
	// The round tiers in three levels; a box (grunt, brute) cannot go lower.
	const native = habitats?.guardian(entity.key, tier);
	const levels = native ? undefined : mobLodTemplates(tier);
	let body: TransformNode;
	let lod: Lod | undefined;
	if (native) {
		body = native;
	} else if (levels !== undefined) {
		body = new TransformNode(entity.key, scene);
		lod = lodOf(body, levels);
	} else {
		const box = CreateBox(entity.key, { width: t.radius * 2, depth: t.radius * 2, height: tier === 2 ? 1.5 : 0.9 }, scene);
		box.material = tierMats.get(tier) ?? mats.other;
		body = box;
	}
	const ring = new CombatMarker(`${entity.key}-tele`, mats.tele, 'slam');
	const fill = new CombatMarker(`${entity.key}-tele-fill`, mats.teleFill, 'slam');
	return { kind: 'mob', body, lod, ring, fill, tier, edge: false, culled: false, lastHp: Number.NaN, stopUntil: 0, ...hpBar(entity.key, mats.hpFill) };
}

// ---- mobs crossing between rooms ----
// A mob that follows a player across leaves its room (its entity goes) and
// arrives next door as a new entity a message later. Its mesh is held a
// moment where it vanished at a side; the newcomer of the same tier beside
// it takes the mesh over and glides into place: no blink, no hop.
const CROSS_HOLD_MS = 500;
const CROSS_SLIDE_MS = 150;
/** How near (m) a newcomer must be to a held mob to be it. */
const CROSS_MATCH = 3;
const crossing = new Map<string, { visual: MobVisual; until: number }>();
/** Mobs just killed (their entity goes too, but they are not crossing). */
const killedAt = new Map<string, number>();
function adoptCrossing(entity: RenderedEntity): MobVisual | undefined {
	const m = mobFields(entity);
	const arriving = placeIn(entity.zoneId, m.x, m.y, 0);
	for (const [key, held] of crossing) {
		const at = held.visual.body.position;
		if (held.visual.tier !== (m.tier || 1) || Math.hypot(at.x - arriving.x, at.z - arriving.z) > CROSS_MATCH) continue;
		crossing.delete(key);
		held.visual.slide = { from: at.clone(), start: performance.now() };
		return held.visual;
	}
	return undefined;
}

function visualFor(entity: RenderedEntity, mine: boolean): Visual {
	let visual = visuals.get(entity.key);
	if (visual !== undefined) return visual;
	if (isMob(entity)) {
		visual = adoptCrossing(entity) ?? createMob(entity);
	} else {
		visual = createPlayer(entity, mine);
	}
	visuals.set(entity.key, visual);
	return visual;
}

function dispose(visual: Visual): void {
	// (The bar's fill goes with its back, a body's levels with their node.)
	for (const node of Object.values(visual)) if (node instanceof TransformNode && !node.isDisposed()) node.dispose();
}

const HP_W = 1.2;
const HP_FILL_W = 1.16;
/**
 * A health bar over a head: a billboarded back with the fill as its child,
 * just in front of it (never z-fighting with it) and anchored at its left
 * edge, so it drains right to left.
 */
function hpBar(key: string, fillMat: StandardMaterial): HpBar {
	const hpBack = CreatePlane(`${key}-hpb`, { width: HP_W, height: 0.14 }, scene);
	hpBack.material = mats.hpBack;
	hpBack.billboardMode = Mesh.BILLBOARDMODE_ALL;
	hpBack.isPickable = false;
	const hpFill = CreatePlane(`${key}-hpf`, { width: HP_FILL_W, height: 0.1 }, scene);
	// Origin at the left edge: scaling x shortens it from the right.
	hpFill.position.x = HP_FILL_W / 2;
	hpFill.bakeCurrentTransformIntoVertices();
	hpFill.material = fillMat;
	hpFill.isPickable = false;
	hpFill.parent = hpBack;
	// A plane faces -z; the billboard turns that toward the camera.
	hpFill.position.set(-HP_FILL_W / 2, 0, -0.01);
	return { hpBack, hpFill, hpShown: Number.NaN };
}

/** Place the bar at `at` and ease its fill toward `share` (0..1). */
function showHp(bar: HpBar, at: Vector3, share: number, dtMs: number): void {
	bar.hpBack.position.copyFrom(at);
	const target = Math.max(0, Math.min(1, share));
	bar.hpShown = Number.isNaN(bar.hpShown) ? target : bar.hpShown + (target - bar.hpShown) * (1 - Math.exp(-dtMs / 90));
	if (Math.abs(target - bar.hpShown) < 1e-3) bar.hpShown = target;
	bar.hpFill.scaling.x = Math.max(1e-3, bar.hpShown);
	bar.hpFill.isVisible = bar.hpShown > 2e-3;
}

// ---- kill / saved popups (DOM labels anchored to invisible meshes) ----
type Popup = { mesh: Mesh; until: number; zone: string; x: number; y: number; born: number };
/** A popup rises this far (m) over POPUP_RISE_MS as it appears. */
const POPUP_RISE = 0.5;
const POPUP_RISE_MS = 300;
const popups = new Map<string, Popup>();
let popupSeq = 0;

/** The room a kill happened in, from its fact key (`…:pit.<x>.<y>:…`). */
function killRoom(key: string, fallback: string): string {
	return /:(pit\.-?\d+\.-?\d+):/.exec(key)?.[1] ?? fallback;
}

function popup(key: string, zoneId: string, x: number, y: number, text: string, className: string, ttlMs: number): void {
	let p = popups.get(key);
	if (p === undefined) {
		const mesh = CreateBox(`popup-${popupSeq++}`, { size: 0.01 }, scene);
		mesh.isVisible = false;
		p = { mesh, until: 0, zone: killRoom(key, zoneId), x, y, born: performance.now() };
		mesh.position.copyFrom(placeIn(p.zone, x, y, 1.2));
		popups.set(key, p);
	}
	p.until = performance.now() + ttlMs;
	stage.labels.set(`popup:${key}`, p.mesh, text, 0.6, `pit-pop ${className}`);
}

// Another player's laser, or a leg of one that came from the room next door.
pit.on('beam', (b, zoneId) => {
	const points = [placeIn(zoneId, b.x, b.y, b.z), ...b.path.map((h) => placeIn(zoneId, h.x, h.y, h.z)), placeIn(zoneId, b.endX, b.endY, b.endZ)];
	beam(points, b.hit !== undefined ? beamMats.hit : beamMats.miss, 0.04, BEAM_MS * 2);
});
pit.on('kill', (kill, zoneId) => {
	// Killed, not crossing: never held at the side.
	const key = `${zoneId}:${kill.mob}`;
	killedAt.set(key, performance.now());
	if (myVisual && kill.killer === pit.hello()?.entity && zoneId === pit.room()) {
		hitStops += 1;
		myVisual.stopUntil = Math.max(myVisual.stopUntil, performance.now() + 80);
	}
	const held = crossing.get(key);
	if (held !== undefined) {
		dispose(held.visual);
		crossing.delete(key);
	}
});

// ---- input ----
const sampler = new InputSampler(window, host?.paused, 'melee');
const swingCue = new SwingCue();
client.on('authority', () => swingCue.reset());
client.on('delta', zone => {
	const id = pit.hello()?.entity;
	const authority = client.authority;
	if (id === undefined || !authority || authority.zoneId !== zone) return;
	const row = authority.replica.get(id);
	if (!row || !isPlayer(row) || document.hidden) return swingCue.reset();
	swingCue.observe(playerFields(row), performance.now());
});
const fieldPad = new FieldPad();
const commandFrames = new InputPacer({
	tickRate: () => client.authority?.connection.welcome?.tickRate,
	waiting: () => client.waitingInputs
});

// Ranged: R, a click or RT fires along the view (first person: where you
// look; third person: the camera's heading). The laser bounces off walls,
// obstacles, ramps and the floor; the room resolves it lag-compensated
// (C toggles it per shot).
let fireQueued = false;
let chargeQueued: Charge | false = false;
let lastFireAt = 0;
let compensated = true;
window.addEventListener('keydown', (e) => {
	if (host?.paused()) return;
	if (e.code === 'KeyR' && !e.repeat) fireQueued = true;
	const charge = keyboardCharge(e);
	if (charge && !document.querySelector('.pit-rooms.chart-open')) chargeQueued = charge;
});
window.addEventListener('blur', () => { chargeQueued = fireQueued = false; fieldPad.reset(); });
// Third person, a left drag orbits the camera: fire on release, and only
// if the mouse stayed put. Pointer events, not mouse events: Babylon
// cancels pointerdown, so Chromium sends no mousedown/mouseup.
const CLICK_SLOP_PX = 5;
let clickFrom: { x: number; y: number } | undefined;
canvas.addEventListener('pointerdown', (e) => {
	if (e.button !== 0) return;
	if (stage.view() === 'first') {
		// The first click only captures the mouse.
		if (document.pointerLockElement === canvas) fireQueued = true;
		return;
	}
	clickFrom = { x: e.clientX, y: e.clientY };
});
window.addEventListener('pointerup', (e) => {
	if (e.button !== 0 || clickFrom === undefined) return;
	if (Math.hypot(e.clientX - clickFrom.x, e.clientY - clickFrom.y) <= CLICK_SLOP_PX) fireQueued = true;
	clickFrom = undefined;
});

function sendCommandFrame(): void {
	const body = playerFields({ fields: client.predicted() ?? {} });
	if (waitsForRoom(body, pit.room(), client.pendingInputCount)) return sampler.keep();
	const s = sampler.sample();
	const arrival = pit.arrival.snapshot();
	if (arrival?.status === 'pending' && arrival.kind !== 'handoff') {
		chargeQueued = fireQueued = false;
		clickFrom = undefined;
		pit.noteArrivalInput(client.sendInput(exploreIdle));
		return;
	}
	// RT held fires at the fire cooldown.
	if (s.fire) fireQueued = true;
	const move = cameraRelative(s, stage.cameraForward());
	const aim = stage.aim();
	const first = stage.view() === 'first';
	let input: PitInput = {
		mx: toAxis(move.x),
		my: toAxis(move.y),
		buttons: pitButtons(s, body, first, exploring),
		yaw: aim.yaw,
		pitch: aim.pitch,
		shot: 0,
		delayMs: 0
	};
	const now = performance.now();
	const blocked = !!host?.paused() || !!document.querySelector('.pit-rooms.chart-open');
	const pad = activeGamepad();
	if (fieldPad.read(pad, blocked || document.hidden || !document.hasFocus()) === 'blast')
		chargeQueued = (pad?.buttons[6]?.value ?? 0) >= 0.5 ? 'bore' : 'blast';
	if (blocked || body.drive) chargeQueued = fireQueued = false;
	const ready = now - lastFireAt >= (PIT_RULES.fireCooldown * 1000) / 30;
	if (chargeQueued && ready) {
		input = { ...input, buttons: chargeButtons(input.buttons, chargeQueued, first) };
		lastFireAt = chargeFireTime(now, chargeQueued);
	} else if (fireQueued && ready) {
		const shot = pit.aimShot(aim.yaw, aim.pitch, compensated, first);
		if (shot !== undefined) {
			input = { ...input, ...shot.input, buttons: input.buttons | shot.input.buttons };
			lastFireAt = now;
			marker(shot.record);
		}
	}
	chargeQueued = fireQueued = false;
	pit.noteArrivalInput(client.sendInput(input));
}

// ---- shot markers: yellow where you saw it land, then green (the room
// confirmed the hit) or red (it missed) ----
const markerMats = {
	pending: material(scene, 'marker-pending', '#ffd166'),
	hit: material(scene, 'marker-hit', '#3ddc84'),
	miss: material(scene, 'marker-miss', '#ff5252')
};
for (const m of Object.values(markerMats)) m.emissiveColor = m.diffuseColor.clone();
const beamMats = {
	shot: material(scene, 'laser-beam', '#ff3b5c'),
	hit: material(scene, 'laser-hit', '#3ddc84'),
	miss: material(scene, 'laser-miss', '#ff8a8a')
};
for (const m of Object.values(beamMats)) {
	m.emissiveColor = m.diffuseColor.clone();
	m.disableLighting = true;
}
const sparkMat = material(scene, 'laser-spark', '#ffe28a');
sparkMat.emissiveColor = sparkMat.diffuseColor.clone();
sparkMat.disableLighting = true;
sparkMat.backFaceCulling = false;
/** How long a beam and its impact marks stay (ms). */
const BEAM_MS = 220;
const SPARK_MS = 700;
// Beams, impact marks and shot balls come from pools sized for the peak
// (a shot every 0.4 s: about three in flight, each with a predicted and a
// room beam, up to four marks and a ball that waits for its verdict).
/** Points in every pooled beam: the longest path (origin, LASER_BOUNCES + 1 hits, an end). */
const BEAM_POINTS = 8;
type Beam = { tube: Mesh; born: number; ms: number };
const liveBeams = new Set<Beam>();
let beamSeq = 0;
const beamPool = new Pool<Beam>(
	'beams',
	16,
	() => {
		const path = Array.from({ length: BEAM_POINTS }, (_, i) => new Vector3(i, 0, 0));
		const tube = CreateTube(`laser-${beamSeq++}`, { path, radius: 0.05, tessellation: 6, cap: Mesh.CAP_ALL, updatable: true }, scene);
		tube.isPickable = false;
		return { tube, born: 0, ms: 1 };
	},
	(b) => b.tube.setEnabled(false)
);
/** `points` stretched to BEAM_POINTS by splitting its last leg evenly (no zero-length legs). */
function beamPath(points: Vector3[]): Vector3[] {
	const path = points.slice(0, BEAM_POINTS);
	const to = path.pop()!;
	const from = path[path.length - 1]!;
	const parts = BEAM_POINTS - path.length;
	for (let i = 1; i <= parts; i += 1) path.push(Vector3.Lerp(from, to, i / parts));
	return path;
}
/** Draw a beam through `points` (scene space) that fades out. */
function beam(points: Vector3[], mat: StandardMaterial, radius: number, ms: number): void {
	if (points.length < 2) return;
	const b = beamPool.take();
	CreateTube('', { path: beamPath(points), radius, instance: b.tube });
	b.tube.refreshBoundingInfo();
	b.tube.material = mat;
	b.tube.visibility = 1;
	b.tube.setEnabled(true);
	b.born = performance.now();
	b.ms = ms;
	liveBeams.add(b);
}
scene.onBeforeRenderObservable.add(() => {
	const now = performance.now();
	for (const b of liveBeams) {
		const t = (now - b.born) / b.ms;
		b.tube.visibility = Math.max(0, 1 - t);
		if (t < 1) continue;
		liveBeams.delete(b);
		beamPool.release(b);
	}
});
let sparkSeq = 0;
const sparkPool = new Pool<Mesh>(
	'sparks',
	24,
	() => {
		const disc = CreateDisc(`spark-${sparkSeq++}`, { radius: 0.22, tessellation: 10 }, scene);
		disc.material = sparkMat;
		disc.isPickable = false;
		return disc;
	},
	(disc) => disc.setEnabled(false)
);
/** An impact mark at a bounce, lying on the surface (facing its normal). */
function spark(at: Vector3, normal: Vector3): void {
	const disc = sparkPool.take();
	disc.position.copyFrom(at.add(normal.scale(0.02)));
	disc.lookAt(at.add(normal));
	disc.setEnabled(true);
	setTimeout(() => sparkPool.release(disc), SPARK_MS);
}
let ballSeq = 0;
const ballPool = new Pool<Mesh>(
	'shot-balls',
	12,
	() => {
		const ball = CreateSphere(`shot-${ballSeq++}`, { diameter: 0.35, segments: 6 }, scene);
		ball.isPickable = false;
		return ball;
	},
	(ball) => ball.setEnabled(false)
);
/** A room-local normal in scene axes. */
const sceneNormal = (n: readonly [number, number, number]) => new Vector3(n[0], n[2], n[1]);
function marker(record: ShotRecord): void {
	// The beam leaves from just below the aim (in first person one from the
	// eye itself would sit on the crosshair) and follows the predicted
	// bounces, one impact mark per surface it met.
	const [ox, oy, oz] = record.origin;
	const points = [placeIn(record.zone, ox, oy, oz - 0.3), ...record.path.map((p) => placeIn(record.zone, p.point[0], p.point[1], p.point[2]))];
	beam(points, beamMats.shot, 0.05, BEAM_MS);
	record.path.forEach((p, i) => {
		if (p.normal !== undefined) spark(points[i + 1]!, sceneNormal(p.normal));
	});
	const ball = ballPool.take();
	ball.material = markerMats.pending;
	ball.position.copyFrom(points[points.length - 1]!);
	ball.setEnabled(true);
	// The verdict and the give-up timer both put it back (only the first counts).
	let back = false;
	const release = () => {
		if (back) return;
		back = true;
		ballPool.release(ball);
	};
	const done = () => setTimeout(release, 1200);
	pit.verdict(record.id).then((v) => {
		if (!back) {
			ball.material = v.hit !== undefined ? markerMats.hit : markerMats.miss;
			ball.position.copyFrom(placeIn(record.zone, v.x, v.y, v.z));
		}
		// The room's own beam, thin: green if it hit.
		const room = [placeIn(record.zone, ox, oy, oz - 0.3), ...v.path.map((h) => placeIn(record.zone, h.x, h.y, h.z))];
		if (v.path.length === 0) room.push(placeIn(record.zone, v.x, v.y, v.z));
		beam(room, v.hit !== undefined ? beamMats.hit : beamMats.miss, 0.02, BEAM_MS * 2);
		if (v.hit !== undefined) landed(0.3);
		done();
	});
	setTimeout(release, 4000);
}
// ---- off-screen culling ----
// Babylon skips drawing what is off screen, but still computes the world
// matrix and bounds of every enabled mesh, and the frame loop would still
// place and animate it. An entity wholly outside the view (with a margin)
// has every mesh disabled and is not updated at all; it snaps to its
// current state when it comes back.
const frustum = new ViewFrustum();
function setCulled(visual: Visual, culled: boolean): void {
	if (visual.culled === culled) return;
	visual.culled = culled;
	// Disabled: off Babylon's active-mesh pass. The bar's fill goes with its
	// back (the frame re-enables only top-level meshes).
	if (culled) for (const node of Object.values(visual)) if (node instanceof TransformNode && node.parent === null) node.setEnabled(false);
	// Back on screen: the bar snaps to the health instead of easing from the old one.
	else visual.hpShown = Number.NaN;
}
/** Per-frame cost of the entity loop and of Babylon's render (CPU), smoothed. */
const cullStats = { drawn: 0, culled: 0, loopMs: 0, renderMs: 0 };
const smooth = (avg: number, sample: number) => avg + (sample - avg) * 0.05;
let renderStart = 0;
scene.onBeforeRenderObservable.add(() => (renderStart = performance.now()));
scene.onAfterRenderObservable.add(() => (cullStats.renderMs = smooth(cullStats.renderMs, performance.now() - renderStart)));

// ---- hit feel: hit stop and screen shake ----
// Drawing only: the rooms simulate everyone at one pace, so a stop freezes
// the drawn attacker and target and they catch up after it. Input is read
// and sent throughout; bars, beams and marks keep moving.
/** Light visual contact pause (ms), increasing with hit strength. */
const STOP_MS = [20, 30] as const;
/** A hit taking this share of health (or more) stops longest and shakes hardest. */
const BIG_HIT = 0.25;
const trauma = new Trauma({ x: 0.2, y: 0.14, roll: 0.05 });
/** A mob this close to you when you are hit is taken as the one that hit you (m). */
const ATTACKER_NEAR = 5;
const hitSize = (drop: number) => Math.min(1, drop / BIG_HIT);
/** Hit stops so far (for tests and the console). */
let hitStops = 0;
function hitStop(visual: Visual, size: number): void {
	hitStops += 1;
	visual.stopUntil = Math.max(visual.stopUntil, performance.now() + STOP_MS[0] + (STOP_MS[1] - STOP_MS[0]) * size);
}
/** Your drawn self (set by the frame loop). */
let myVisual: PlayerVisual | undefined;
let mySwing = 0;
/** One of your hits landed (`size` 0..1): you pause and the view jolts a little. */
function landed(size: number): void {
	if (myVisual !== undefined) hitStop(myVisual, size);
	trauma.add(0.3);
}
type Hit = { visual: Visual; size: number };
/** Hits seen this frame (health drops), attributed once every entity is placed. */
const hits: Hit[] = [];
function attributeHits(): void {
	for (const { visual, size } of hits) {
		hitStop(visual, size);
		if (visual === myVisual) {
			trauma.add(0.3 + 0.3 * size);
			// The nearest mob is taken as the one that hit you.
			let nearest: Visual | undefined;
			let best = ATTACKER_NEAR;
			for (const other of visuals.values()) {
				if (other.kind !== 'mob' || other.culled) continue;
				const d = Vector3.Distance(other.body.position, visual.body.position);
				if (d < best) [nearest, best] = [other, d];
			}
			if (nearest !== undefined) hitStop(nearest, size);
		} else if (visual.kind === 'mob' && myVisual !== undefined && mySwing > 0) {
			// Struck while your blade is out and within its reach: yours.
			if (Vector3.Distance(visual.body.position, myVisual.body.position) < ATTACK_REACH + 1) landed(size);
		}
	}
	hits.length = 0;
}
/** Note a hit when `visual`'s health share fell since last frame. */
function watchHealth(visual: Visual, share: number): void {
	const drop = visual.lastHp - share;
	if (drop > 1e-6) hits.push({ visual, size: hitSize(drop) });
	visual.lastHp = share;
}

// A crosshair in first person.
const crosshair = div('pit-crosshair', document.body);
crosshair.textContent = '+';

// ---- frame ----
let arrivalFrame: Parameters<typeof pit.reportArrivalFrame>[0] | undefined;
scene.onAfterRenderObservable.add(() => {
	if (arrivalFrame !== undefined) {
		pit.reportArrivalFrame({ ...arrivalFrame, sceneReady: arrivalFrame.sceneReady && scene.getActiveIndices() > 0 });
		arrivalFrame = undefined;
	}
});
stage.onFrame((now, dtMs) => {
	applySky(dtMs);
	commandFrames.update(now, sendCommandFrame);
	const here = pit.room();
	const hereRoom = here === undefined ? undefined : parseRoom(here);
	if (hereRoom !== undefined) moveOrigin(hereRoom);
	rock.begin(stage.camera.target);
	const hello = pit.hello();
	const authority = client.authority;
	// One copy of a mob crossing between two watched rooms.
	const rendered = withoutHomeCopies(client.render());
	if (hello) pit.earth?.draw(earthView, hello.seed, here, rendered, id => client.zone(id));
	const seen = new Set<string>();
	let me: { at: Vector3; hp: number; dead: boolean } | undefined;
	let playerRendered = false;
	let walkerSample: WaterWalkerSample | undefined;
	let stats: PitFields | undefined;
	const loopStart = performance.now();
	frustum.update(scene);
	// Levels of detail from the camera (its last rendered spot; the band absorbs a frame's move).
	const eye = scene.activeCamera?.globalPosition ?? Vector3.ZeroReadOnly;
	lodCounts.fill(0);
	for (const chunk of chunks.values()) if (!chunk.dressing) for (const lod of chunk.lods) noteLod(lod, eye);
	let drawn = 0;
	let culled = 0;
	for (const entity of rendered) {
		if (isPit(entity)) {
			const fields = pitFields(entity);
			if (entity.zoneId === here) stats = fields;
			const chunk = chunks.get(entity.zoneId);
			if (chunk?.city.length && !entity.stale) {
				const city = fields.cityDamage;
				const changed = chunk.damage?.length !== city.length || city.some((v, i) => chunk.damage![i] !== v);
				if (changed) {
					chunk.damage = city.slice();
					for (const { member, instance } of chunk.city) instance.setEnabled(cityStanding(city, member));
					toldCity = undefined;
				}
				if (here === entity.zoneId && toldCity !== here) {
					const [x, y] = chunk.room;
					const parts = ruins(rendered).get(here) ?? [];
					if (parts.length >= fields.ruin) {
						pit.pures.tellPieces({ seed: chunk.seed, x, y, damage: whole(parts), city, parking: fields.parking, loose: new Uint8Array() });
						toldCity = here;
					}
				}
			}
			continue;
		}
		// Pillars are static: every room's are drawn with its chunk. All else is
		// drawn by the WebGPU page only.
		if (!isMob(entity) && !isPlayer(entity)) continue;
		// Yours: predicted, or the SDK's hold of it during a doorway handoff.
		const mine =
			entity.predicted || (authority !== undefined && hello !== undefined && entity.zoneId === authority.zoneId && entity.id === hello.entity);
		const at = (x: number, y: number, height: number) => placeIn(entity.zoneId, x, y, height);
		const visual = visualFor(entity, mine);
		seen.add(entity.key);
		const visible = !entity.stale;
		if (visual.kind === 'mob') watchHealth(visual, mobFields(entity).hp / 100);
		else {
			const p = playerFields(entity);
			watchHealth(visual, p.dead ? 0 : p.hp / PLAYER_HP);
			if (mine) {
				myVisual = visual;
				mySwing = p.swing;
			}
		}
		// Off screen (never your own): nothing to place or animate.
		if (cullOn && !mine && visible) {
			const f = visual.kind === 'mob' ? mobFields(entity) : playerFields(entity);
			const lift = f.z ?? (visual.kind === 'mob' ? groundAt(entity.zoneId, f.x, f.y) : 0);
			const radius = visual.kind === 'mob' ? Math.max(TIERS[visual.tier]?.tele ?? 1, 1.5) : ATTACK_REACH;
			const out = !frustum.onScreen(at(f.x, f.y, lift + 1), radius);
			setCulled(visual, out);
			if (out) {
				culled += 1;
				continue;
			}
		} else setCulled(visual, false);
		drawn += 1;
		if (visual.kind === 'mob') {
			const mob = mobFields(entity);
			// Hit stop: held where it was (the bar still drains).
			if (now < visual.stopUntil) {
				if (visible) groundContact(visual);
				showHp(visual, visual.hpBack.position, mob.hp / 100, dtMs);
				continue;
			}
			const { x, y } = mob;
			const ground = mob.z ?? groundAt(entity.zoneId, x, y);
			const bodyHeight = PIT_RULES.mobHeights[visual.tier] ?? 0.9;
			const height = ground + bodyHeight * 0.5;
			visual.edge = Math.max(Math.abs(x), Math.abs(y)) > ROOM_SIZE / 2 - CROSS_MATCH;
			const slide = visual.slide;
			const k = slide === undefined ? 1 : (now - slide.start) / CROSS_SLIDE_MS;
			if (slide !== undefined && k < 1) visual.body.position.copyFrom(Vector3.Lerp(slide.from, at(x, y, height), easeOutCubic(k)));
			else {
				visual.slide = undefined;
				visual.body.position.copyFrom(at(x, y, height));
			}
			visual.body.rotation.y = -mob.face;
			if (visual.lod !== undefined) noteLod(visual.lod, eye);
			const hp = mob.hp / 100;
			const top = height * 2 - ground + 0.35;
			showHp(visual, at(x, y, top), hp, dtMs);
			const tele = mob.tele / 255;
			const winding = mob.state === 2;
			visual.ring.setEnabled(visible && winding);
			visual.fill.setEnabled(visible && winding);
			if (winding) {
				const area = markerSample(visual.area, entity.zoneId, x, y, ground, TIERS[visual.tier]?.tele ?? 1, bodyHeight);
				visual.area = area;
				visual.ring.slam(area, 1);
				visual.ring.position.copyFrom(at(area.x, area.y, 0));
				visual.fill.position.copyFrom(at(area.x, area.y, 0.01));
				visual.fill.slam(area, Math.max(0.05, tele));
			}
			visual.body.scaling.setAll(winding ? 1 + 0.15 * tele : 1);
			for (const m of [visual.body, visual.hpBack]) m.setEnabled(visible);
		} else {
			const player = playerFields(entity);
			if (entity.authoritative && !entity.stale && entity.zoneId === here && entity.id === hello?.entity) playerRendered = true;
			const { x, y, z, dead, face } = player;
			if (mine && initialYaw) {
				stage.camera.alpha = initialYaw(x, y);
				initialYaw = undefined;
			}
			if (now < visual.stopUntil) {
				if (visible) groundContact(visual);
				showHp(visual, visual.hpBack.position, dead ? 0 : player.hp / PLAYER_HP, dtMs);
				if (mine) me = { at: visual.body.position, hp: player.hp, dead };
				continue;
			}
			visual.body.position.copyFrom(at(x, y, 0.9 + z));
			if (mine && visible && !dead) {
				const room = parseRoom(entity.zoneId);
				const patch = chunks.get(entity.zoneId)?.ground;
				const ground = patch?.waterBed(x, y, z) ?? NaN;
				if (room !== undefined && patch && Number.isFinite(ground)) {
					walkerSample = { room, x, y, depth: patch.waterLevel(x, y, z) - ground, lift: Math.max(0, z - ground) };
				}
			}
			visual.body.material = dead ? mats.dead : mine ? mats.me : mats.other;
			visual.nose.position.copyFrom(at(x + Math.cos(face) * 0.5, y + Math.sin(face) * 0.5, 1.3 + z));
			visual.nose.rotation.y = -face;
			// Blade sweeps through the swing cone while `swing` counts down to 0.
			const missed = mine && visible ? swingCue.missedFace(player, performance.now()) : undefined;
			const swing = missed === undefined ? player.swing : SWING_FRAMES / 2;
			const attackFace = missed ?? face;
			const sweep = swing > 0 ? ((SWING_FRAMES - swing) / SWING_FRAMES) * 2 * SWING_HALF - SWING_HALF : -Math.PI / 2.5;
			const a = attackFace + sweep;
			visual.blade.position.copyFrom(at(x + Math.cos(a) * 0.8, y + Math.sin(a) * 0.8, 1.0 + z));
			visual.blade.rotation.y = -a;
			visual.blade.setEnabled(visible && !dead);
			visual.arc.setEnabled(visible && !dead && swing > 0);
			if (visible && !dead && swing > 0) visual.arc.swing(entity.zoneId, x, y, z, attackFace);
			const label = `${player.name} · L${player.level}`;
			// First person: you are the camera (no body, no label or bar of your own).
			const hidden = mine && stage.view() === 'first';
			if (hidden) stage.labels.delete(entity.key);
			else stage.labels.set(entity.key, visual.body, mine ? `${label} (you)` : label, 1.4, mine ? 'me' : '');
			const top = 2.05 + z;
			showHp(visual, at(x, y, top), dead ? 0 : player.hp / PLAYER_HP, dtMs);
			visual.hpBack.setEnabled(visible && !hidden);
			visual.body.setEnabled(visible && !hidden);
			visual.nose.setEnabled(visible && !dead && !hidden);
			if (mine) me = { at: visual.body.position, hp: player.hp, dead };
		}
		if (visible) groundContact(visual);
	}
	water.observePlayer(walkerSample, now, reducedMotion.matches);
	attributeHits();
	cullStats.drawn = drawn;
	cullStats.culled = culled;
	cullStats.loopMs = smooth(cullStats.loopMs, performance.now() - loopStart);
	for (const [key, visual] of visuals) {
		if (seen.has(key)) continue;
		// Gone at a side, not killed: it may be crossing (held a moment).
		if (visual.kind === 'mob' && visual.edge && !visual.culled && !killedAt.has(key)) {
			crossing.set(key, { visual, until: now + CROSS_HOLD_MS });
			visuals.delete(key);
			continue;
		}
		dispose(visual);
		stage.labels.delete(key);
		visuals.delete(key);
	}
	for (const [key, held] of crossing) {
		if (now < held.until) continue;
		dispose(held.visual);
		crossing.delete(key);
	}
	for (const [key, at] of killedAt) if (now - at > 2000) killedAt.delete(key);
	for (const [key, p] of popups) {
		p.mesh.position.copyFrom(placeIn(p.zone, p.x, p.y, 1.2 + tween(0, POPUP_RISE, now - p.born, POPUP_RISE_MS)));
		if (now < p.until) continue;
		p.mesh.dispose();
		stage.labels.delete(`popup:${key}`);
		popups.delete(key);
	}
	setTunnelFocus(undefined);
	if (me !== undefined) {
		const feet = me.at.y - 0.9;
		const chunk = here && chunks.get(here);
		if (chunk && chunk.ground?.covered && stage.view() === 'third') {
			setTunnelFocus({
				room: { seed: chunk.seed, x: chunk.room[0], y: chunk.room[1] },
				x: me.at.x, y: me.at.z, z: feet + 0.75
			});
		}
		// Match the WebGPU habitat orbit as the player descends into a basin.
		stage.follow(me.at.x, me.at.z, dtMs, feet, habitats || (chunk && chunk.ground?.cuts) ? feet + 0.75 : 0);
		updateHabitats(me.at, dtMs);
	}
	stage.shake(trauma.update(dtMs / 1000));
	crosshair.style.display = stage.view() === 'first' ? '' : 'none';

	// The server's own copy of you (authoritative, behind by the round
	// trip): a wireframe ghost in the room that owns you.
	const authoritative = client.predictor?.authoritative();
	let ghostGap: number | undefined;
	if (authoritative !== undefined && authority !== undefined) {
		const g = playerFields({ fields: authoritative });
		ghost.position.copyFrom(placeIn(authority.zoneId, g.x, g.y, 0.9 + g.z));
		if (me !== undefined) ghostGap = Math.hypot(ghost.position.x - me.at.x, ghost.position.z - me.at.z);
	}
	ghost.setEnabled(ghostOn && authoritative !== undefined && !(stage.view() === 'first' && (ghostGap ?? 0) < 0.8));
	interestRing.setEnabled(!habitats && me !== undefined && hello !== undefined);
	if (me !== undefined && hello !== undefined) {
		interestRing.position.set(me.at.x, 0, me.at.z);
		interestRing.scaling.setAll(hello.viewRadius);
	}

	// ---- HUD ----
	hud.frame({ entities: rendered.length });
	const pending = stats?.pending ?? 0;
	const tickMs = stats?.tickMs ?? 0;
	const tickMax = stats?.tickMaxMs ?? 0;
	hud.row('You', host ? host.name : api.last === undefined ? '—' : `${api.last.name} · ${api.last.principal}`);
	hud.row('HP', me === undefined ? '—' : me.dead ? 'dead' : String(me.hp));
	hud.row('Facts pending (zone)', String(pending));
	hud.row('Facts saved (zone)', String(stats?.committed ?? 0));
	hud.row('My unsaved kills', String(pit.unsaved.size));
	hud.row('Kills in this room', String(stats?.kills ?? 0));
	hud.row('Room tick interval', `${tickMs.toFixed(1)} ms avg · ${tickMax.toFixed(1)} max`);
	const predictor = client.predictor;
	hud.row('Prediction', client.predictionEnabled ? 'on (pit_step as WASM)' : 'off (raw round trip)');
	hud.row('Pending inputs', String(predictor?.pending.length ?? 0));
	hud.row('Ack seq', String(predictor?.lastAck ?? 0));
	hud.row('Corrections', `${corrections} (last ${lastCorrection.toFixed(3)} m)`);
	hud.row('Entities drawn / off screen', `${cullStats.drawn} / ${cullStats.culled}`);
	hud.row('LOD near / mid / far', `${lodCounts[0]} / ${lodCounts[1]} / ${lodCounts[2]}${lodOn ? '' : ' (off: all full)'}`);
	hud.row('Triangles drawn', String(Math.round(scene.getActiveIndices() / 3)));
	hud.row('Frame CPU', `entities ${cullStats.loopMs.toFixed(2)} ms · render ${cullStats.renderMs.toFixed(2)} ms`);
	hud.row('Ghost gap', ghostGap === undefined ? '—' : `${ghostGap.toFixed(2)} m`);
	const around = [...pit.neighbours().values()];
	hud.row('Next door', `${around.filter((s) => s === 'watching').length} rooms watched · ${around.filter((s) => s === 'asleep').length} asleep (not woken)`);
	const awake = [...pit.near()];
	hud.row('Wake rooms in reach (N)', pit.wakeRooms() ? `on · ${awake.length === 0 ? 'no doorway in reach' : `keeping ${awake.join(', ')} awake`}` : 'off (every neighbour a passive watcher)');
	tintMobs(pit.content().pack);
	const r = pit.rangedStats;
	hud.row('Ranged', `${r.shots} shots · ${r.confirmedHits} hits confirmed · ${r.agreed}/${r.resolved} as seen · last rewind ${r.lastAgeMs.toFixed(0)} ms${compensated ? '' : ' (compensation OFF)'}`);
	hud.row('Interest', hello === undefined ? '—' : `${hello.viewRadius} m ring · ${rendered.filter((e) => isMob(e) && !e.stale).length} mobs replicated`);
	if (here !== undefined) showRoom(here);
	panels.update(now, rendered, me, stage.view() === 'first');
	hud.row('First playable frame', pit.arrivalStatus());
	const arrival = pit.arrival.snapshot();
	if (arrival?.status === 'pending') {
		const chunk = here === undefined ? undefined : chunks.get(here);
		arrivalFrame = {
			attempt: arrival.id,
			playerRendered: playerRendered && me !== undefined,
			sceneReady: chunk !== undefined && chunk.biome !== undefined && chunk.seed === hello?.seed &&
				chunk.node.isEnabled() && scene.activeCamera !== null && scene.isReady()
		};
	}
});

declare global {
	interface Window {
		mobpit?: unknown;
	}
}
window.mobpit = {
	preparation: preparation.stats,
	client,
	api,
	pitApi,
	pit,
	scene,
	rooms,
	boards,
	camera: stage.camera,
	cameraState: () => [stage.camera.alpha, stage.camera.beta, stage.camera.radius],
	setCamera(alpha: number, beta: number, radius: number) {
		stage.camera.alpha = alpha;
		stage.camera.beta = beta;
		stage.camera.radius = radius;
		stage.camera.inertialAlphaOffset = 0;
		stage.camera.inertialBetaOffset = 0;
		stage.camera.inertialRadiusOffset = 0;
	},
	origin: () => origin,
	habitatStats: () => ({
		enabled: habitats !== undefined,
		rooms: [...chunks.values()].filter(c => c.dressing).length,
		triangles: [...chunks.values()].reduce((n, c) => n + (c.dressing?.triangles ?? 0), 0),
		waveFrames: habitats?.waves?.updates ?? 0
	}),
	feel: () => ({
		trauma: trauma.value,
		hitStops,
		pools: Object.fromEntries([beamPool, sparkPool, ballPool].map((p) => [p.name, { size: p.size, active: p.active }]))
	})
};

let stopped = false;
export function stop(): void {
	if (stopped) return;
	stopped = true;
	sampler.dispose();
	pit.close();
	stage.engine.dispose();
}

// Grid never fetches the optional renderer module. A WebGL-only checkout
// without it remains completely playable with the default room materials.
if (wantsHabitat) {
	void import('./fallback-habitats.ts').then(module => module.loadFallbackHabitat(scene, params)).then((loaded) => {
		if (!loaded || scene.isDisposed) return;
		habitats = loaded;
		canvas.dataset.habitats = 'ready';
		if (!host) {
			hud.root.classList.add('webgpu-hud');
			document.body.classList.toggle('habitat-play', !debug);
			hud.root.id = 'habitat-debug';
			const lifetime = new AbortController();
			const sky = loaded.sky;
			const field = habitatHeading(lifetime.signal, true, sky !== undefined);
			heading = field;
			shownSeed = undefined;
			field.compass.setAttribute('aria-expanded', String(debug));
			if (!debug && params.get('hud') === '0') document.body.classList.add('habitat-hidden');
			function remember(values: Record<string, string>) {
				const url = new URL(location.href);
				for (const [key, value] of Object.entries(values)) {
					params.set(key, value);
					url.searchParams.set(key, value);
				}
				history.replaceState(history.state, '', url);
			}
			function cycleWeather() {
				const mode = Math.max(0, weatherModes.indexOf(params.get('weather') ?? 'live'));
				remember({ weather: weatherModes[(mode + 1) % weatherModes.length]! });
				field.button.blur();
			}
			function cycleHour() {
				if (!sky) return;
				const hour = nextSolarHour(sky.hour);
				sky.setHour(hour);
				remember({ hour: String(hour), rate: '0' });
				field.clock.blur();
			}
			field.compass.onclick = () => {
				debugToggle?.click();
				field.compass.blur();
			};
			field.button.onclick = cycleWeather;
			if (sky) field.clock.onclick = cycleHour;
			window.addEventListener('keydown', (event) => {
				if (!habitatShortcut(event)) return;
				switch (event.key.toLowerCase()) {
					case 't': cycleWeather(); break;
					case 'y': cycleHour(); break;
					case 'h': if (!debug) document.body.classList.toggle('habitat-hidden'); break;
				}
			}, { signal: lifetime.signal });
			scene.onDisposeObservable.addOnce(() => {
				lifetime.abort();
				heading = undefined;
				document.body.classList.remove('habitat-play', 'habitat-hidden');
			});
		}
		// Distant, cheap rooms retain a muted plain floor; native color and
		// substrate replace it as their detailed room enters the view.
		for (const floor of templates.floors) if (floor.material) (floor.material as StandardMaterial).diffuseTexture = null;
		scene.ambientColor = new Color3(0.38, 0.32, 0.25);
		// The live replica is untouched; rebuild the old debug visuals with
		// native actor mesh templates on the next draw.
		for (const [key, visual] of visuals) {
			dispose(visual);
			stage.labels.delete(key);
		}
		visuals.clear();
		for (const held of crossing.values()) dispose(held.visual);
		crossing.clear();
	}).catch(() => undefined);
}

// The same browser is the same player: back in the room you were last in.
(async () => {
	// Start on the world's live content (the packs are built in).
	const zone = await join(pit, forcedZone);
	if (stopped) return;
	origin = parseRoom(zone) ?? origin;
	await pit.connectForArrival(zone);
	// Loading the ground and compiling WebGL shaders can block the first
	// animation frame long enough for mobs to reach the arriving player.
	// Only a sampled input above counts toward the first playable frame.
	if (!stopped && pit.arrival.snapshot()?.status === 'pending') client.sendInput(exploreIdle);
})().catch((error: unknown) => {
	hud.row('Status', String(error));
	host?.fail(String(error));
});
