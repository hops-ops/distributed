// What is carried, seen from the side: one path for each, 84 by 29.
import type { Charge } from '../charges.ts';
import type { GunId } from './loadouts.ts';

/** Anything the weapon wheel can put in hand. */
export type Carried = GunId | Charge | 'hands' | 'grenade' | 'smoke';

export const SHAPES: Record<Carried, string> = {
	assault: 'M1 9h8l6-3h18V4h3V1h9v4h3v2h22v2h12v4H70v2H50v4l3 7-9 1-3-11h-8l-3 10h-7l3-11h-9L3 20H1z',
	pistol: 'M18 4h3V2h4v2h31V2h3v2h4v9H43v7H32l-2 8H17l6-16h-5zM34 14l-1 4h8v-4z',
	rifle:
		'M1 12l13-2h12l4-3h5V5h-8V1h8l2 1h11l4-2h4v6h-5l-3-1h-5v3h15v2h23v3H57l-2 2H44l-1 6h-8v-6h-8l-5 8h-6l4-9H14L3 20H1z',
	shotgun: 'M1 12l13-4h13V6h14v2h40v4H70v4H48v-2H25l-4 9h-6l2-10-14 8H1z',
	laser: 'M3 8h22l4-4h9V2h9v3h8v3h8V6h5v2h10v3h4v4h-6v3H59v2H46l-3-4H32l-4 10h-9l3-11h-8L5 18z',
	launcher:
		'M1 3l10 4h13V5h20V2h5v3h3v2h8l5-4h8l10 6v1l-10 6h-8l-5-4H49l3 11h-6l-4-11h-4l1 9h-5l-3-9H11L1 16z',
	hands: 'M12 4l3-3 36 15 3-6 3 2-2 5 14 6c3 1 3 5 0 5-2 0-3-1-4-2l-13-5-3 5-3-2 2-4z',
	blast: 'M37 7V4h3c0-3 3-4 6-3l-1 3c-2-1-2 0-2 0h3v3a11 11 0 1 1-9 0z',
	bomb: 'M24 8h10v19H24zM36 8h11v19H36zM49 8h10v19H49zM24 16h10v3H24zM36 16h11v3H36zM49 16h10v3H49zM40 7V3h10V1h3v5H43v1z',
	bore: 'M10 9h12l14-4v19l-14-4H10zM40 12h20V7l14 7.5-14 7.5v-5H40z',
	grenade: 'M37 2h9v3h7l3 11h-3l-2-8h-3a10.5 10.5 0 1 1-12 0h1zM33 15h18v-2H33zM33 20h18v-2H33z',
	smoke: 'M34 5h3V2h9v2h7l2 9h-3l-1-6h-2v21H34zM34 12h15v-2H34zM34 22h15v-2H34z'
};

export const icon = (id: Carried) =>
	`<svg viewBox="0 0 84 29" aria-hidden="true"><path fill="currentColor" fill-rule="evenodd" d="${SHAPES[id]}"/></svg>`;
