import { readdir, rm } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { copyDomain, root, ui } from '../../../domains/scripts/sources.mjs';

await rm(join(ui, 'domains'), { recursive: true, force: true });
for (const name of await readdir(root)) {
	if (existsSync(join(root, name, 'js/src/components.ts')) && name !== 'commerce') {
		await copyDomain(name, ui);
	}
}
