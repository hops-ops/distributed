import { createServer } from 'node:http';
import { access, readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { once } from 'node:events';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const shell = fileURLToPath(new URL('./Studio.svelte', import.meta.url));
const operationView = fileURLToPath(new URL('./Operation.svelte', import.meta.url));
const page = '<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Package preview</title><link rel="stylesheet" href="/preview.css"></head><body><script type="module" src="/preview.js"></script></body></html>';

async function catalog(entry, contract) {
  try {
    await access(entry);
    return `import { title, stories } from ${JSON.stringify(entry)};`;
  } catch (error) {
    if (error.code !== 'ENOENT' || !contract) throw error;
    const stories = contract.operations.map(({ name, source, command }) => ({
      id: name, name, props: { source, command }
    }));
    return `
      import Operation from ${JSON.stringify(operationView)};
      const title = ${JSON.stringify(contract.title)};
      const stories = ${JSON.stringify(stories)}.map(story => ({ ...story, component: Operation }));
    `;
  }
}

async function bundle(root, entry, contract) {
  const tools = createRequire(resolve(root, 'package.json'));
  const { build } = tools('esbuild');
  const { compile } = tools('svelte/compiler');
  const result = await build({
    stdin: {
      contents: `
        import { mount } from 'svelte';
        import Studio from ${JSON.stringify(shell)};
        ${await catalog(entry, contract)}
        mount(Studio, { target: document.body, props: { title, stories } });
      `,
      resolveDir: root
    },
    absWorkingDir: root,
    outfile: 'preview.js',
    bundle: true,
    format: 'esm',
    platform: 'browser',
    conditions: ['svelte'],
    write: false,
    plugins: [{
      name: 'svelte',
      setup(builder) {
        builder.onLoad({ filter: /\.svelte$/ }, async ({ path }) => ({
          contents: compile(await readFile(path, 'utf8'), {
            filename: path, generate: 'client', css: 'injected'
          }).js.code,
          resolveDir: dirname(path)
        }));
      }
    }]
  });
  return new Map(result.outputFiles.map(file => [
    '/' + file.path.split(/[\\/]/).pop(), file.contents
  ]));
}

/** Serve one locally authored story catalog on loopback. */
export async function startPreview({
  root = process.cwd(),
  stories = 'preview/stories.mjs',
  port = Number(process.env.PORT ?? 0),
  watch = false,
  contract
} = {}) {
  if (!Number.isInteger(port) || port < 0 || port > 65535) {
    throw new Error('PORT must be an integer between 0 and 65535');
  }
  const entry = resolve(root, stories);
  let assets = await bundle(root, entry, contract);
  const server = createServer(async (req, res) => {
    const respond = (status, type, body) => {
      res.writeHead(status, { 'content-type': type, 'cache-control': 'no-store' });
      res.end(body);
    };
    if (req.headers.host !== `127.0.0.1:${server.address().port}`) {
      return respond(403, 'text/plain', 'Open the preview URL printed in the terminal');
    }
    if (req.method !== 'GET') return respond(405, 'text/plain', 'Method not allowed');
    switch (req.url?.split('?')[0]) {
      case '/':
        if (watch) {
          try {
            assets = await bundle(root, entry, contract);
          } catch (error) {
            const message = String(error).replace(/[&<>]/g, char => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[char]);
            return respond(500, 'text/html; charset=utf-8', `<pre role="alert">${message}</pre>`);
          }
        }
        return respond(200, 'text/html; charset=utf-8', page);
      case '/preview.js':
        return respond(200, 'text/javascript', assets.get('/preview.js'));
      case '/preview.css':
        return respond(200, 'text/css', assets.get('/preview.css') ?? '');
      default:
        return respond(404, 'text/plain', 'Not found');
    }
  });
  server.listen(port, '127.0.0.1');
  await once(server, 'listening');
  return {
    url: `http://127.0.0.1:${server.address().port}/`,
    close: () => new Promise((done, reject) => server.close(error => error ? reject(error) : done()))
  };
}

export async function serve(options = {}) {
  const preview = await startPreview({ ...options, watch: true });
  console.log(`Package preview at ${preview.url}`);
}
