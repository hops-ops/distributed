// One player joins the entrance room of a running preview, the way the page
// does: a ticket from the gateway's dev route and the room's WebSocket, both
// through Vite. Run from `examples/game/client` (it imports that client):
//
//   node /path/to/join.mjs http://127.0.0.1:5173
import { pathToFileURL } from 'node:url';

const base = process.argv[2] ?? 'http://127.0.0.1:5173';
const client = pathToFileURL(`${process.cwd()}/`);
const { createMobPitClient } = await import(new URL('src/mobpit/client.ts', client).href);
const { DevApi } = await import(new URL('src/shared/dev-api.ts', client).href);

const kept = new Map();
const storage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, String(value)) };

const timer = setTimeout(() => {
	console.error(`no room answered at ${base} within 60 s`);
	process.exit(1);
}, 60_000);

const api = new DevApi({ base, name: () => 'Preview', storage });
const pit = createMobPitClient({ api, roomsBase: base, wake: false });
const welcome = await pit.connectForArrival('pit.0.0');
const hello = await pit.ready;
clearTimeout(timer);
console.log(`joined pit.0.0 at room ${hello.roomX},${hello.roomY}: ${welcome.schema.kinds.map((kind) => kind.name).join(', ')}`);
pit.client.close();
process.exit(0);
