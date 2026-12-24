<script>
  import { onMount, tick } from 'svelte';

  let { endpoint = '/__preview/architecture' } = $props();
  let info = $state.raw(null);
  let problem = $state('');
  let selected = $state('Read models');
  let drawer;
  let body;
  const sections = ['Read models', 'Projections', 'Database', 'Aggregates', 'Events', 'Coordination'];

  async function show(section, headingId) {
    selected = section;
    await tick();
    body?.scrollTo(0, 0);
    if (headingId) document.getElementById(headingId)?.focus();
  }

  function writesTo(projection, model) {
    return projection.table === model.table_name ||
      projection.outputs?.some(output => output.table === model.table_name);
  }

  onMount(() => {
    const abort = new AbortController();
    fetch(endpoint, { signal: abort.signal }).then(async response => {
      const result = await response.json();
      if (!response.ok) throw new Error(result.error ?? 'Architecture request failed');
      info = result;
    }).catch(error => {
      if (!abort.signal.aborted) problem = String(error);
    });
    return () => abort.abort();
  });
</script>

{#snippet sourceCode(label, path)}
  {#if info.sourceFiles?.[path]}
    <details>
      <summary>{label}</summary>
      <p class="source-path"><code>{path}</code></p>
      <pre tabindex="0" aria-label={label}><code>{info.sourceFiles[path]}</code></pre>
    </details>
  {/if}
{/snippet}

<button onclick={() => drawer.showModal()}>How it’s made</button>

<dialog bind:this={drawer} aria-labelledby="architecture-title">
  <header>
    <h2 id="architecture-title">How it’s made</h2>
    <button onclick={() => drawer.close()} aria-label="Close walkthrough">Close</button>
  </header>

  {#if problem}
    <p class="message" role="alert">{problem}</p>
  {:else if !info}
    <p class="message" role="status">Loading architecture…</p>
  {:else}
    <nav aria-label="Walkthrough sections">
      {#each info.flow?.length ? [...sections, 'Mark-read flow'] : sections as section}
        <button aria-pressed={selected === section} onclick={() => show(section)}>{section}</button>
      {/each}
    </nav>
    <div class="body" bind:this={body}>
      {#if selected === 'Read models'}
        {@render sourceCode('Read model Rust source', info.readModelSource)}
        {#each info.readModels ?? [] as model (model.table_name)}
          {@const projections = (info.projections ?? []).filter(item => writesTo(item, model))}
          <article>
            <h3>{model.model_name}</h3>
            {#if model.source && model.source !== info.readModelSource}
              {@render sourceCode('Read model Rust source', model.source)}
            {/if}
            <p>
              Database table
              {#if info.database?.tables.some(table => table.name === model.table_name)}
                <button class="reference" onclick={() => show('Database', 'table-' + model.table_name)}><code>{model.table_name}</code></button>
              {:else}
                <code>{model.table_name}</code>
              {/if}
            </p>
            {#each projections as projection (projection.name)}
              <p>
                Projector
                <button class="reference" onclick={() => show('Projections', 'projection-' + projection.name)}><code>{projection.name}</code></button>
                · {projection.active ? 'Mounted in preview' : 'Available to hosts'}
              </p>
            {/each}
            <table>
              <thead><tr><th>Column</th><th>Type</th><th>Constraint</th></tr></thead>
              <tbody>
                {#each model.columns.filter(column => !column.skipped && column.column_name) as column}
                  <tr>
                    <td><code>{column.column_name}</code></td>
                    <td>{typeof column.column_type === 'string' ? column.column_type : Object.keys(column.column_type)[0]}</td>
                    <td>{column.primary_key ? 'Primary key' : column.nullable ? 'Nullable' : 'Required'}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
            {#if model.relationships.length}
              <h4>Relationships</h4>
              <ul>
                {#each model.relationships as relation}
                  <li><code>{relation.field_name}</code> → {relation.target_model} via <code>{relation.foreign_key ?? relation.through}</code></li>
                {/each}
              </ul>
            {:else}
              <p>No relationships declared.</p>
            {/if}
          </article>
        {:else}
          <p>This package declares no relational read models.</p>
        {/each}
      {:else if selected === 'Projections'}
        {@const sources = [...new Set((info.projections ?? []).map(projection => projection.source).filter(Boolean))]}
        {#each sources as path}
          {@render sourceCode('Projection Rust source', path)}
        {/each}
        {#each info.projections ?? [] as projection (projection.name)}
          <article>
            <h3 id={'projection-' + projection.name} tabindex="-1">{projection.name}</h3>
            <p>
              {#if projection.version != null}v{projection.version} · {/if}{projection.active ? 'Mounted in preview' : 'Available to hosts'}
            </p>
            {#if projection.description}<p>{projection.description}</p>{/if}
            {#each projection.outputs ?? [] as output}
              <p>Writes <code>{output.model}</code> to <code>{output.table}</code></p>
            {:else}
              {#if projection.model ?? projection.table}
                <p>Writes to <code>{projection.model ?? projection.table}</code></p>
              {/if}
            {/each}
            {#if projection.ordering}
              <p>Source ordering <code>{projection.ordering}</code></p>
            {/if}
            {#if projection.triggers?.length}
              <table>
                <thead><tr><th>Input event</th><th>Read-model operation</th></tr></thead>
                <tbody>
                  {#each projection.triggers as trigger}
                    <tr>
                      <td><code>{trigger.name}</code> · v{trigger.version}</td>
                      <td>
                        {#each trigger.operations as operation}
                          <div>{operation.kind} <code>{operation.model}</code></div>
                        {/each}
                      </td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            {/if}
            {@render sourceCode('Projection write mutation', projection.mutation)}
            {#each projection.mutations ?? [] as path (path)}
              {@render sourceCode(path.split('/').at(-1), path)}
            {/each}
          </article>
        {:else}
          <p>No projections listed for this package.</p>
        {/each}
      {:else if selected === 'Database'}
        {#if info.database?.tables?.length}
          <p>Schema created in the preview’s {info.database.dialect} database.</p>
          {#each info.database.tables as table (table.name)}
            <article>
              <h3 id={'table-' + table.name} tabindex="-1">{table.name}</h3>
              <p>Read model <code>{table.model}</code></p>
              {#each table.statements as statement (statement.name)}
                <pre class="ddl" tabindex="0" aria-label={(statement.kind === 'table' ? 'Table ' : 'Index ') + statement.name + ' DDL'}><code>{statement.sql}</code></pre>
              {:else}
                <p>No schema statement returned for this table.</p>
              {/each}
            </article>
          {/each}
        {:else}
          <p>{info.database ? 'This package declares no relational tables.' : 'This preview does not provide a database schema.'}</p>
        {/if}
      {:else if selected === 'Aggregates'}
        {#each info.aggregates ?? [] as aggregate (aggregate.name)}
          <article>
            <h3>{aggregate.name}</h3>
            <p>Event stream type <code>{aggregate.name}</code></p>
            {#if info.sourceFiles?.[aggregate.source]}
              {@render sourceCode('Aggregate Rust source', aggregate.source)}
            {:else}
              <p><code>{aggregate.source}</code></p>
            {/if}
          </article>
        {:else}
          <p>No sourced aggregate declarations found.</p>
        {/each}
      {:else if selected === 'Events'}
        {#if info.eventPublication}<p>{info.eventPublication}</p>{/if}
        {#each info.aggregates ?? [] as aggregate (aggregate.name)}
          <article>
            <h3>{aggregate.name}</h3>
            <ul>
              {#each aggregate.events as event}
                <li>
                  <code>{event.name}</code> · v{event.version}
                  {#if event.published != null} · {event.published ? 'Publishes a domain event' : 'Stream event'}{/if}
                </li>
              {/each}
            </ul>
          </article>
        {:else}
          <p>No sourced aggregate events found.</p>
        {/each}
      {:else if selected === 'Coordination'}
        {#each [['Sagas', info.sagas], ['Process managers', info.processManagers]] as [label, definitions]}
          <article>
            <h3>{label}</h3>
            {#each definitions ?? [] as definition}
              {#if typeof definition === 'string'}
                <p>{definition}</p>
              {:else}
                <h4>{definition.name}</h4>
                {#if definition.description}<p>{definition.description}</p>{/if}
                {@render sourceCode('Rust source', definition.source)}
              {/if}
            {:else}
              <p>None declared</p>
            {/each}
          </article>
        {/each}
        {#each info.handlers ?? [] as handler}
          <article>
            <h3>{handler.name}</h3>
            <p>{handler.description}</p>
            <p><code>{handler.source}</code></p>
          </article>
        {/each}
      {:else}
        <ol>
          {#each info.flow as step}<li>{step}</li>{/each}
        </ol>
      {/if}
    </div>
  {/if}
</dialog>

<style>
  button { font: inherit; color: inherit; cursor: pointer; background: #fffef6; padding: .4rem .55rem; border: 1px solid #a6b19e; border-radius: .25rem; }
  dialog {
    color: #25332a; background: #f6f6eb; border: 1px solid #a6b19e; border-radius: .5rem 0 0 .5rem;
    box-sizing: border-box; inset: 0 0 0 auto; margin: 0; padding: 0;
    width: min(48rem, 100vw); max-width: none; height: 100dvh; max-height: none;
  }
  dialog[open] { display: flex; flex-direction: column; }
  dialog::backdrop { background: #16271cb0; }
  header { display: flex; justify-content: space-between; align-items: center; border-bottom: 1px solid #cdd5c2; padding: 1rem 1.2rem; }
  h2 { font: 500 1.65rem Georgia, serif; margin: 0; }
  nav { display: flex; flex-wrap: wrap; gap: .4rem; padding: .8rem 1.2rem; border-bottom: 1px solid #cdd5c2; }
  nav button { font-size: .8rem; }
  button[aria-pressed=true] { background: #dce7cb; border-color: #9eb28b; }
  .body, .message { padding: .75rem 1.2rem; }
  .body { min-height: 0; overflow: auto; }
  article { padding: .8rem 0; border-bottom: 1px solid #cdd5c2; }
  h3, h4, p, ul { margin: 0 0 .55rem; }
  h3 { font-size: 1rem; overflow-wrap: anywhere; }
  li { margin: .35rem 0; }
  p, ul, ol, table { font-size: .85rem; overflow-wrap: anywhere; }
  table { width: 100%; border-collapse: collapse; }
  th, td { border-bottom: 1px solid #dce2d3; text-align: left; padding: .38rem .3rem; }
  th { color: #455943; }
  code { font: .8em ui-monospace, monospace; }
  .reference { background: transparent; border: 0; padding: 0; color: #315644; text-decoration: underline; text-underline-offset: .16em; }
  details { margin: .75rem 0; border: 1px solid #cdd5c2; border-radius: .35rem; }
  summary { cursor: pointer; font-size: .85rem; font-weight: 600; padding: .65rem .7rem; }
  .source-path { padding: 0 .7rem; color: #455943; }
  pre { margin: .5rem 0 0; max-height: 28rem; overflow: auto; padding: .75rem; background: #e8eddf; font: .8rem/1.55 ui-monospace, monospace; }
  pre code { font: inherit; }
  .ddl { white-space: pre-wrap; overflow-wrap: anywhere; border-radius: .35rem; }
</style>
