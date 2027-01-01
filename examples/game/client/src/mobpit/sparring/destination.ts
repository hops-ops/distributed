/** Only named combat destinations may override the signed-in room. */
const choices = ['spar', 'practice', 'counter', 'sword', 'waves'] as const;
export type FightStart = typeof choices[number];

export function fightChoice(params: URLSearchParams): FightStart | undefined {
	const key = params.get('fight');
	return choices.find(choice => choice === key);
}
