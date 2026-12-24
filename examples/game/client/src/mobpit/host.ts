import type { GameTicketSource } from '@hops-ops/distributed/game';

export interface WebGpuHost {
	zone: string;
	contentVersion: string;
	roomOrigin: string;
	ticket: GameTicketSource;
	url: (zone: string) => string;
	liveVersion: () => Promise<string>;
	name: string;
	principal: string;
}

export let host: WebGpuHost | undefined;

export function setWebGpuHost(value: WebGpuHost): void {
	host = value;
}
