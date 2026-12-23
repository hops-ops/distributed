/** SurveyMark::kind in the shared Rust field guide, in wire order. */
export const destinations = ['garden', 'smithy', 'tree', 'fall', 'home', 'vent', 'deep'] as const;
export type Destination = typeof destinations[number];
export function destination(kind: number): Destination | undefined {
	return destinations[kind - 1];
}
export const destinationName = {
	garden: 'Kitchen garden', smithy: 'Foundry', tree: 'Fig tree', fall: 'Waterfall',
	home: 'Nearest house', vent: 'Volcanic rift', deep: 'Dive site'
} as const;
