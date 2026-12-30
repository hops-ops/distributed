/**
 * Hold a build of the spike to the shared query-plan corpus, and time it
 * beside the browser's TypeScript evaluator.
 *
 *   (cd js && npm ci && npm run build)
 *   node tests/live-engine-wasm/check.mjs target/live-engine-wasm/sizes/json-all-z.wasm
 */
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { compareReplicaOrder, evaluateReplicaFilter } from '../../js/dist/replica/index.js';
import { bind, encode } from './loader.mjs';

const path = process.argv[2];
const module = await WebAssembly.compile(await readFile(path));
assert.deepEqual(WebAssembly.Module.imports(module), []);
const wasm = (await WebAssembly.instantiate(module)).exports;

const json = (value) => new TextEncoder().encode(JSON.stringify(value));
const { call, output } = bind(wasm, path.includes('compact') ? encode : json);

const corpus = JSON.parse(
	await readFile(new URL('../fixtures/client-query-plan-corpus.json', import.meta.url), 'utf8')
);
const claims = Object.fromEntries(corpus.claims.map(({ name, value }) => [name, value]));
const describe = (entry) => ({
	table: 'rows',
	fields: corpus.fields.map(({ field, codec }) => [field, codec]),
	key: ['id'],
	policy: entry.rowPolicy ?? null,
	where: entry.where ?? null,
	claims,
	order_by: entry.orderBy
});

let decided = 0;
let pages = 0;
for (const entry of corpus.cases) {
	const plan = call('plan', describe(entry));
	const undecided = entry.undecided ?? [];
	for (const record of corpus.records) {
		const expected =
			entry.unknown.includes(record.id) || undecided.length > 0
				? 2
				: Number(entry.matches.includes(record.id));
		assert.equal(call('evaluate', record, plan), expected, `${entry.name}: row ${record.id}`);
		decided += 1;
	}
	if (wasm.list === undefined || undecided.length > 0) continue;
	// Rows arrive one by one, in no order; the list sorts them as SQL does.
	const list = call('list', [], plan);
	const rows = [];
	for (const record of corpus.records) {
		if (call('apply', record, list) !== 1) continue;
		const [left, entered] = output(2);
		assert.equal(left, 0xffffffff);
		rows.splice(entered, 0, record.id);
	}
	assert.deepEqual(rows.slice(entry.offset, entry.offset + entry.limit), entry.expected, entry.name);
	pages += 1;
}
console.log(`corpus: ${corpus.cases.length} cases, ${decided} decisions, ${pages} pages agree`);

if (wasm.publish !== undefined) {
	// 100 reads of 20 rows, one per owner: a row wakes its owner's read only.
	const policy = {
		kind: 'cmp',
		value: { column: 'owner', op: 'eq', rhs: { kind: 'claim', value: { header: 'x-user-id' } } }
	};
	const row = (id, owner) => ({ ...corpus.records[0], id, owner });
	let any;
	for (let user = 0; user < 100; user += 1) {
		const plan = call('plan', {
			...describe({ orderBy: [], rowPolicy: policy }),
			claims: { 'x-user-id': `u${user}` }
		});
		any = plan;
		const read = call('open', undefined, plan);
		const held = Array.from({ length: 20 }, (_, at) => ({ id: `u${user}-${at}` }));
		call('wait', held, read);
	}
	const woken = (key, change) => output(call('publish', [[{ id: key }, change]], any));
	assert.deepEqual(woken('new', row('new', 'u7')), [7]);
	assert.deepEqual(woken('new', row('new', 'nobody')), []);
	assert.deepEqual(woken('u9-3', null), [9]);
	assert.deepEqual(woken('u11-0', row('u11-0', 'u12')).sort(), [11, 12]);
	time('publish a row that wakes nobody, 100 reads', 20_000, () =>
		woken('new', row('new', 'nobody'))
	);
}

if (wasm.list !== undefined) {
	// Random edits of 30 rows against a page of 5: whenever the list answers,
	// it holds what filtering and sorting every row again would give.
	const limit = 5;
	const orderBy = [{ rank: 'desc_nulls_last' }, { completed: 'asc' }];
	const plan = call('plan', {
		...describe({ where: { priority: { _gte: 2 } }, orderBy }),
		limit
	});
	const table = new Map();
	const page = () =>
		[...table.values()]
			.filter((row) => row.priority >= 2)
			.sort(
				(a, b) =>
					(b.rank ?? -1) - (a.rank ?? -1) ||
					Number(a.completed) - Number(b.completed) ||
					(a.id < b.id ? -1 : 1)
			)
			.slice(0, limit);
	let state = 1;
	const random = (below) => (state = (state * 48271) % 2147483647) % below;
	let list = call('list', [], plan);
	let shown = [];
	const answers = [0, 0, 0];
	for (let step = 0; step < 5_000; step += 1) {
		const id = `row-${String(random(30)).padStart(2, '0')}`;
		const rank = random(6);
		const row = {
			...corpus.records[0],
			id,
			priority: random(5),
			rank: rank === 0 ? null : rank,
			completed: random(2) === 1
		};
		table.set(id, row);
		const answer = call('apply', row, list);
		answers[answer] += 1;
		if (answer === 1) {
			const [left, entered] = output(2);
			if (left !== 0xffffffff) shown.splice(left, 1);
			if (entered !== 0xffffffff) shown.splice(entered, 0, id);
			shown.length = Math.min(shown.length, limit);
		} else if (answer === 2) {
			list = call('list', page(), plan);
			shown = page().map(({ id }) => id);
		}
		assert.deepEqual(shown, page().map(({ id }) => id), `step ${step}`);
	}
	console.log(
		`lists: 5000 edits: ${answers[1]} changed the page, ${answers[0]} did not, ${answers[2]} need the server`
	);
}

const typical = corpus.cases.find(({ name }) => name === 'where-numeric-range');
const plan = call('plan', describe(typical));
const literal = (value) => ({ kind: 'literal', value });
const filter = {
	input: literal(typical.where),
	fields: corpus.fields,
	relationships: [],
	rowPolicy: { kind: 'unrestricted' }
};
let next = 0;
const record = () => corpus.records[next++ % corpus.records.length];
time('evaluate one row, WebAssembly', 100_000, () => call('evaluate', record(), plan));
time('evaluate one row, TypeScript', 100_000, () => evaluateReplicaFilter(filter, record(), {}, {}));

if (wasm.list !== undefined) {
	const { limit, ...unlimited } = describe({ orderBy: [{ priority: 'desc' }] });
	const plan = call('plan', unlimited);
	const rows = Array.from({ length: 1000 }, (_, at) => ({
		...corpus.records[0],
		id: String(at).padStart(4, '0'),
		priority: 1000 - at
	}));
	const list = call('list', rows, plan);
	let at = 0;
	time('move one row in a list of 1,000, WebAssembly', 5_000, () => {
		at = (at * 31 + 7) % 1000;
		call('apply', { ...rows[at], priority: (at * 17) % 1000 }, list);
	});
}

/** Time per call in the fastest of many rounds: other programs only add. */
function time(what, calls, work) {
	let fastest = Infinity;
	for (let round = 0; round < 50; round += 1) {
		const start = performance.now();
		for (let at = 0; at < calls / 50; at += 1) work();
		fastest = Math.min(fastest, performance.now() - start);
	}
	console.log(`${what}: ${((fastest * 1e3) / (calls / 50)).toFixed(1)} us`);
}
