// Only copy the framework bindings. UI demos and app models stay in their owners' repositories.
import { copyFile, mkdir, readdir } from 'node:fs/promises';
import { runtimeModules } from './build.mjs';

const source = new URL('../../js/ui/src/', import.meta.url);
const output = new URL('runtime/', import.meta.url);
await mkdir(output, { recursive: true });
const inputs = new Map(runtimeModules.map(name => [name + '.ts', 'runtime/' + name + '.ts']));
inputs.set('styles.css', 'styles.css');
for (const item of await readdir(output, { withFileTypes: true })) {
  if (!item.isFile() || !inputs.has(item.name)) throw Error('Unexpected SDK file ' + item.name);
}
for (const [dest, path] of inputs) {
  await copyFile(new URL(path, source), new URL(dest, output));
}
