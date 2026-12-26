<script>
  import { runPreviewOperation } from './client.mjs';

  let { example, endpoint = example.endpoint } = $props();
  let drawer;
  let document = $state('');
  let variables = $state('{}');
  let html = $state('');
  let css = $state('');
  let data = $state.raw({});
  let problem = $state('');
  let running = $state(false);
  let tab = $state('GraphQL');

  function escape(value) {
    return String(value ?? '').replace(/[&<>"']/g, token => ({
      '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'
    })[token]);
  }

  function render(template, values) {
    return template.replace(/\{\{\s*([\w.]+)\s*\}\}/g, (_, path) => {
      const value = path.split('.').reduce(
        (parent, key) => parent != null && Object.hasOwn(parent, key) ? parent[key] : undefined,
        values
      );
      return escape(value);
    });
  }

  const source = $derived(
    "<!doctype html><html><head><meta charset=utf-8><meta http-equiv=Content-Security-Policy content=\"default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\">" +
    `<style>${css.replace(/<\/style/gi, '<\\/style')}</style></head><body>${render(html, data)}</body></html>`
  );

  async function execute() {
    if (running) return;
    running = true;
    problem = '';
    try {
      data = await runPreviewOperation(
        endpoint,
        { name: 'Playground query', document },
        JSON.parse(variables)
      );
    } catch (error) {
      problem = error.message;
    } finally {
      running = false;
    }
  }

  function open() {
    document = example.document;
    variables = JSON.stringify(example.variables ?? {}, null, 2);
    html = example.html;
    css = example.css;
    data = {};
    problem = '';
    tab = 'GraphQL';
    drawer.showModal();
    void execute();
  }
</script>

<button onclick={open}>Playground</button>

<dialog bind:this={drawer} aria-labelledby="playground-title">
  <header>
    <h2 id="playground-title">Query playground</h2>
    <button onclick={() => drawer.close()}>Close playground</button>
  </header>
  <div class="grid">
    <section class="editors" aria-label="Playground editors">
      <nav aria-label="Playground editors">
        {#each ['GraphQL', 'HTML', 'CSS'] as editor}
          <button aria-pressed={tab === editor} onclick={() => tab = editor}>{editor}</button>
        {/each}
      </nav>
      {#if tab === 'GraphQL'}
        <textarea aria-label="GraphQL query" bind:value={document} spellcheck="false"></textarea>
        {#if example.variables}
          <label class="variables">Variables<textarea rows="3" bind:value={variables} spellcheck="false"></textarea></label>
        {/if}
        <button onclick={execute} disabled={running}>{running ? 'Running…' : 'Run query'}</button>
        {#if problem}<p role="alert">{problem}</p>{/if}
      {:else if tab === 'HTML'}
        <textarea aria-label="HTML template" bind:value={html} spellcheck="false"></textarea>
        <p>Use <code>{'{{path.to.field}}'}</code> to insert a response field. Array indexes start at 0.</p>
      {:else}
        <textarea aria-label="CSS styles" bind:value={css} spellcheck="false"></textarea>
      {/if}
    </section>
    <section class="result" aria-label="Playground result">
      <iframe title="Playground output" sandbox="" srcdoc={source}></iframe>
      <details>
        <summary>GraphQL response</summary>
        <pre>{JSON.stringify(data, null, 2)}</pre>
      </details>
    </section>
  </div>
</dialog>

<style>
  button { font: inherit; color: inherit; cursor: pointer; background: #fffef6; padding: .4rem .55rem; border: 1px solid #a6b19e; border-radius: .25rem; }
  button[aria-pressed=true] { background: #dce7cb; border-color: #9eb28b; }
  dialog {
    color: #25332a; background: #f6f6eb; border: 1px solid #a6b19e; border-radius: .5rem;
    padding: 0; width: min(66rem, 94vw); max-height: 90dvh;
  }
  dialog::backdrop { background: #16271cb0; }
  header { display: flex; align-items: center; justify-content: space-between; gap: .5rem; padding: .9rem 1rem; border-bottom: 1px solid #cdd5c2; }
  h2 { margin: 0; font: 500 1.65rem Georgia, serif; }
  .grid { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 1rem; padding: 1rem; }
  nav { display: flex; gap: .35rem; margin-bottom: .5rem; }
  textarea { box-sizing: border-box; width: 100%; height: 15rem; padding: .6rem; border: 1px solid #a6b19e; font: .8rem/1.5 ui-monospace, monospace; background: #fffef6; resize: vertical; }
  .variables { display: block; font-size: .82rem; }
  .variables textarea { display: block; height: 4.5rem; }
  iframe { box-sizing: border-box; width: 100%; height: 18rem; background: #fffef6; border: 1px solid #a6b19e; }
  summary, p { font-size: .82rem; }
  pre { overflow: auto; max-height: 12rem; padding: .55rem; background: #e7ebdc; }
  @media (max-width: 680px) { .grid { grid-template-columns: 1fr; } }
</style>
