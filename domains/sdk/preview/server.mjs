import { createServer } from 'node:http';
import { access, readFile, realpath } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { once } from 'node:events';
import { dirname, isAbsolute, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { startWorkflowHost } from './workflow-host.mjs';

const shell = fileURLToPath(new URL('./Studio.svelte', import.meta.url));
const operationView = fileURLToPath(new URL('./Operation.svelte', import.meta.url));
const liveWorkflow = fileURLToPath(new URL('./LiveWorkflow.svelte', import.meta.url));
const page = '<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Package preview</title><link rel="stylesheet" href="/preview.css"></head><body><script type="module" src="/preview.js"></script></body></html>';

async function catalog(entry, contract, backend) {
  try {
    await access(entry);
    return `import { title, stories } from ${JSON.stringify(entry)};`;
  } catch (error) {
    if (error.code !== 'ENOENT' || !contract) throw error;
    const stories = contract.operations.map(({ name, source, command }) => ({
      id: name, name, props: { source, command }
    }));
    const live = backend?.projections && contract.workflow
      ? await workflowStory(entry, contract)
      : '';
    return `
      import Operation from ${JSON.stringify(operationView)};
      const title = ${JSON.stringify(contract.title)};
      const stories = ${JSON.stringify(stories)}.map(story => ({ ...story, component: Operation }));
      ${live}
    `;
  }
}

async function workflowStory(entry, contract) {
  const workflow = { ...contract.workflow, package: contract.title };
  const model = contract.architecture?.readModels?.find(model => model.table_name === workflow.result);
  workflow.booleanFields = model?.columns.filter(column => column.column_type === 'Boolean').map(column => column.column_name) ?? [];
  const operation = workflow.document
    ? { name: workflow.query, source: workflow.document }
    : contract.operations.find(item => item.name === workflow.query);
  if (!operation) throw new Error(`Unknown workflow query ${workflow.query}`);
  const read = {
    name: operation.name,
    path: workflow.document ? 'Preview query' : 'graphql/' + operation.name + '.graphql',
    source: operation.source,
    document: operation.source.replace(/@(load|live)\b/g, '')
  };
  const document = workflow.mutation ?? 'mutation Client_applyPreviewChange($commandId: ID!, $input: PreviewChange!) { applyPreviewChange(commandId: $commandId, input: $input) { stream_id } }';
  const write = { name: 'Client_applyPreviewChange', path: 'rust/preview/workflow.rs', document, source: document };
  const components = [{
    name: 'LiveWorkflow.svelte',
    path: '@hops-ops/distributed-domain-sdk/preview',
    source: await readFile(liveWorkflow, 'utf8')
  }];
  const view = resolve(dirname(entry), 'workflow-view.svelte');
  let adapter = 'const View = null;';
  const viewSource = await readFile(view, 'utf8').catch(error => {
    if (error.code === 'ENOENT' && !workflow.components?.length) return undefined;
    throw error;
  });
  if (viewSource !== undefined) {
    adapter = `import View from ${JSON.stringify(view)};`;
    components.push({
      name: 'workflow-view.svelte', path: 'js/preview/workflow-view.svelte',
      source: viewSource,
      children: await Promise.all((workflow.components ?? []).map(async name => ({
        name: name + '.svelte',
        path: 'js/src/' + name + '.svelte',
        source: await readFile(resolve(dirname(entry), '../src', name + '.svelte'), 'utf8')
      })))
    });
  }
  const variables = Object.fromEntries(Object.entries(workflow.variables ?? {})
    .map(([name, preset]) => [name, preset === '$value' ? workflow.value : preset]));
  const first = workflow.heading ?? model?.primary_key?.columns.find(field => Object.hasOwn(workflow.fields, field))
    ?? Object.keys(workflow.fields)[0];
  const story = {
    id: 'live', name: workflow.name, description: workflow.description, live: true,
    components, operations: [read, write], props: { workflow, read, write },
    playground: {
      document: read.document,
      endpoint: '/__preview/playground',
      variables,
      html: `<article><h1>{{${workflow.result}.0.${first}}}</h1></article>`,
      css: 'body { font-family: Georgia, serif; background: #edf0e2; color: #25332a; padding: 1rem; }'
    }
  };
  return `
    import LiveWorkflow from ${JSON.stringify(liveWorkflow)};
    import '@hops-ops/distributed-domain-sdk/styles.css';
    ${adapter}
    const live = ${JSON.stringify(story)};
    stories.unshift({ ...live, component: LiveWorkflow, props: { ...live.props, View } });
  `;
}

async function bundle(root, entry, contract, backend) {
  const tools = createRequire(resolve(root, 'package.json'));
  const { build } = tools('esbuild');
  const { compile } = tools('svelte/compiler');
  const result = await build({
    stdin: {
      contents: `
        import { mount } from 'svelte';
        import Studio from ${JSON.stringify(shell)};
        ${await catalog(entry, contract, backend)}
        mount(Studio, { target: document.body, props: {
          title, directory: ${JSON.stringify(contract?.directory ?? null)},
          hasArchitecture: ${!!(backend?.describe || contract?.architecture)},
          stories: stories.filter(story => !story.live || ${!!backend})
        } });
      `,
      resolveDir: root
    },
    absWorkingDir: root,
    outfile: 'preview.js',
    bundle: true,
    format: 'esm',
    platform: 'browser',
    conditions: ['svelte'],
    loader: { '.graphql': 'text' },
    write: false,
    plugins: [{
      name: 'svelte',
      setup(builder) {
        builder.onResolve({ filter: /^#ui\/[a-z-]+\.js$/ }, ({ path }) => ({
          path: fileURLToPath(new URL('../runtime/' + path.slice(4, -3) + '.ts', import.meta.url))
        }));
        // Use the member's runtime for both its components and the preview shell.
        builder.onResolve({ filter: /^svelte(?:\/|$)/ }, ({ path, kind, resolveDir }) => {
          if (resolveDir !== root) return builder.resolve(path, { kind, resolveDir: root });
        });
        builder.onResolve({ filter: /\?source$/ }, async ({ path, resolveDir }) => {
          const input = await realpath(resolve(resolveDir, path.slice(0, -'?source'.length)));
          const memberPath = relative(await realpath(root), input);
          if (memberPath.startsWith('..') || isAbsolute(memberPath) || !input.endsWith('.svelte')) {
            throw new Error('Preview source must be a Svelte component inside the npm member');
          }
          return { path: input, namespace: 'preview-source' };
        });
        builder.onLoad({ filter: /.*/, namespace: 'preview-source' }, async ({ path }) => ({
          contents: await readFile(path, 'utf8'), loader: 'text'
        }));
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

async function openHost(entry, enabled) {
  if (!enabled) return;
  const path = resolve(dirname(entry), 'host.mjs');
  try {
    await access(path);
  } catch (error) {
    if (error.code === 'ENOENT') return;
    throw error;
  }
  const { startHost } = await import(pathToFileURL(path));
  return startHost();
}

async function readRequest(req) {
  const chunks = [];
  let length = 0;
  for await (const chunk of req) {
    length += chunk.length;
    if (length > 256 * 1024) throw new Error('Preview request is too large');
    chunks.push(chunk);
  }
  return JSON.parse(Buffer.concat(chunks).toString('utf8'));
}

async function describeCatalog(architecture) {
  if (!architecture?.database?.ddl) return architecture;
  const { DatabaseSync } = await import('node:sqlite');
  const sqlite = new DatabaseSync(':memory:');
  try {
    for (const sql of architecture.database.ddl) sqlite.exec(sql);
    const schema = sqlite.prepare(`
      SELECT type AS kind, name, sql FROM sqlite_schema
      WHERE tbl_name = ? AND type IN ('table', 'index') AND sql IS NOT NULL
      ORDER BY CASE type WHEN 'table' THEN 0 ELSE 1 END, name
    `);
    return {
      ...architecture,
      database: {
        dialect: 'SQLite',
        tables: architecture.readModels.map(model => ({
          name: model.table_name,
          model: model.model_name,
          statements: schema.all(model.table_name)
        }))
      }
    };
  } finally {
    sqlite.close();
  }
}

/** Serve one locally authored story catalog on loopback. */
export async function startPreview({
  root = process.cwd(),
  stories = 'preview/stories.mjs',
  port = Number(process.env.PORT ?? 0),
  watch = false,
  live = true,
  contract
} = {}) {
  if (!Number.isInteger(port) || port < 0 || port > 65535) {
    throw new Error('PORT must be an integer between 0 and 65535');
  }
  const entry = resolve(root, stories);
  const backend = await openHost(entry, live) ?? (live && contract?.workflow
    ? await startWorkflowHost(contract.title, createRequire(resolve(root, 'package.json')))
    : undefined);
  let architecture;
  let assets;
  try {
    architecture = await describeCatalog(contract?.architecture);
    if (architecture && backend?.projections) {
      for (const projection of architecture.projections) {
        projection.active = backend.projections.includes(projection.name);
      }
    }
    assets = await bundle(root, entry, contract, backend);
  } catch (error) {
    await backend?.close();
    throw error;
  }
  const server = createServer(async (req, res) => {
    const respond = (status, type, body) => {
      res.writeHead(status, { 'content-type': type, 'cache-control': 'no-store' });
      res.end(body);
    };
    const port = server.address().port;
    if (req.headers.host !== `127.0.0.1:${port}` && req.headers.host !== `localhost:${port}`) {
      return respond(403, 'text/plain', 'Open the preview URL printed in the terminal');
    }
    const path = req.url?.split('?')[0];
    if (path === '/__preview/architecture' && req.method === 'GET' && (backend?.describe || architecture)) {
      try {
        return respond(200, 'application/json', JSON.stringify(backend?.describe ? await backend.describe() : architecture));
      } catch (error) {
        return respond(502, 'application/json', JSON.stringify({ error: String(error) }));
      }
    }
    if (path?.startsWith('/__preview/')) {
      if (!backend) return respond(404, 'text/plain', 'No live preview host');
      if (req.method !== 'POST') return respond(405, 'text/plain', 'Method not allowed');
      if (req.headers.origin !== `http://${req.headers.host}` ||
          req.headers['content-type'] !== 'application/json') {
        return respond(403, 'text/plain', 'Expected a same-origin JSON request');
      }
      try {
        const { status, result } = await backend.request(path, await readRequest(req));
        return respond(status, 'application/json', JSON.stringify(result));
      } catch (error) {
        return respond(400, 'application/json', JSON.stringify({ errors: [{ message: String(error) }] }));
      }
    }
    if (req.method !== 'GET') return respond(405, 'text/plain', 'Method not allowed');
    switch (path) {
      case '/':
        if (watch) {
          try {
            assets = await bundle(root, entry, contract, backend);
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
  try {
    await once(server, 'listening');
  } catch (error) {
    await backend?.close();
    throw error;
  }
  return {
    url: `http://127.0.0.1:${server.address().port}/`,
    async close() {
      await backend?.close();
      await new Promise((done, reject) => server.close(error => error ? reject(error) : done()));
    }
  };
}

export async function serve(options = {}) {
  const preview = await startPreview({ ...options, watch: true });
  console.log(`Package preview at ${preview.url}`);
  for (const signal of ['SIGINT', 'SIGTERM']) {
    process.once(signal, () => preview.close().catch(error => {
      console.error(error);
      process.exitCode = 1;
    }));
  }
}
