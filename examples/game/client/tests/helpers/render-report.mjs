import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

/** Local report. Inline the metrics so it works from file:// with no server. */
export async function writeComparison(directory, reports) {
	const template = await readFile(new URL('./render-report.html', import.meta.url), 'utf8');
	const pairs = reports.filter(r => r.build === 'before').map(a => {
		const b = reports.find(r => r.build === 'after' && a.name === r.name && a.round === r.round);
		if (!b) throw new Error('Missing comparison for ' + a.name);
		return [a, b];
	});
	const data = JSON.stringify(pairs).replaceAll('<', '\\u003c');
	await writeFile(join(directory, 'index.html'), template.replace('/* results */', () => data));
}
