/** The 3D pages run standalone or inside a signed-in application. Only the
 * standalone pages use guest tickets or poll the dev gateway. */
import type { GameTicketSource } from '@hops-ops/distributed/game';
import { DevApi } from '../shared/dev-api.ts';
import { DEFAULT_ZONE, MobPitApi, type MobPitClient } from './client.ts';

export interface PitHost {
	zone: string;
	ticket: GameTicketSource;
	contentVersion: string;
	roomOrigin: string;
	rooms: Map<string, { node: string; status: string; players: number }>;
	url: (zone: string) => string;
	liveVersion: () => Promise<string>;
	controls: HTMLElement;
	stats: HTMLElement;
	paused: () => boolean;
	attach: (pit: MobPitClient) => void;
	fail: (message: string) => void;
}

export let host: PitHost | undefined;

/** Configure the page before loading either renderer. Both own their canvas
 * and input handlers for the lifetime of the document. */
export function setPitHost(value: PitHost): void {
	host = value;
}

/** Share admission, content selection and reconnect policy across renderers. */
export function pitSession(name?: string) {
	const session = host;
	const api = new DevApi({ name: () => name });
	const pitApi = new MobPitApi('', session?.roomOrigin);
	const liveVersion = session?.liveVersion ?? (async () => (await pitApi.content()).state?.version ?? '');
	return {
		api,
		pitApi,
		connection: {
			api: session ? { ticketSource: () => session.ticket } : api,
			url: session?.url,
			liveVersion
		},
		hudOptions: session ? { parent: session.controls, stats: session.stats } : { devApi: api },
		async join(pit: MobPitClient, forcedZone?: string) {
			session?.attach(pit);
			pit.client.setContentVersion(session?.contentVersion ?? await liveVersion().catch(() => ''));
			return session?.zone ?? forcedZone ?? await pitApi.startRoom(api.guest).catch(() => DEFAULT_ZONE);
		}
	};
}
