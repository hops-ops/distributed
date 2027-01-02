/** The 3D pages run standalone or inside a signed-in application. Only the
 * standalone pages use guest tickets or poll the dev gateway. */
import type { GameTicketSource } from '@hops-ops/distributed/game';
import type { CityTravel } from './coppercross.ts';
import { DevApi } from '../shared/dev-api.ts';
import { DEFAULT_ZONE, MobPitApi, type MobPitClient } from './client.ts';

export interface PitHost {
	zone: string;
	/** Transfers ownership of the three entry downloads to the renderer. */
	entry?: { renderer: ArrayBuffer; characters: ArrayBuffer; simulation: WebAssembly.Module };
	stage: (message: string) => void;
	/** This host admits the two named practice destinations. */
	training?: boolean;
	city?: CityTravel;
	ticket: GameTicketSource;
	contentVersion: string;
	roomOrigin: string;
	principal: string;
	name: string;
	url: (zone: string) => string;
	liveVersion: () => Promise<string>;
	paused: () => boolean;
	fail: (message: string) => void;
}

export let host: PitHost | undefined;

/** Configure the page before loading the renderer. It owns its canvas
 * and input handlers for the lifetime of the document. */
export function setPitHost(value: PitHost): void {
	host = value;
}

/** Share admission, content selection and reconnect policy across hosts. */
export function pitSession(name?: string) {
	const session = host;
	const api = new DevApi({ name: () => name, player: '' });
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
		hudOptions: { devApi: session ? undefined : api },
		async join(pit: MobPitClient, forcedZone?: string) {
			pit.client.setContentVersion(session?.contentVersion ?? await liveVersion().catch(() => ''));
			return session?.zone ?? forcedZone ?? await pitApi.startRoom(api.guest).catch(() => DEFAULT_ZONE);
		}
	};
}
