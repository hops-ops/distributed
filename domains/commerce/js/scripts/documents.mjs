import { cp } from 'node:fs/promises';

// Ship the same source documents the reference surface compiles in CI.
await cp(new URL('../../graphql/', import.meta.url), new URL('../dist/graphql/', import.meta.url), {
	recursive: true
});
