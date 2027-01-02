import { fightChoice } from './sparring/destination.ts';

/** The signed-in server resolves destinations from the session. Guest
 * previews can link to rooms, but cannot change the game configuration. */
export function launchParameters(search: string, signedIn: boolean) {
	const params = new URLSearchParams();
	if (!signedIn) {
		const source = new URLSearchParams(search);
		for (const key of ['zone', 'range', 'yard', 'toward', 'find']) {
			const value = source.get(key);
			if (value) params.set(key, value);
		}
		const fight = source.get('fight');
		if (fight && fightChoice(source)) params.set('fight', fight);
	}
	return params;
}

// Only the isolated browser fixtures serialize scene controls into URLs.
export const sceneLinks = false;
