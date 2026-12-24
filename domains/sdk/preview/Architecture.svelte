<script>
  import { onMount } from 'svelte';

  let info = $state.raw(null);
  let problem = $state('');
  let selected = $state('Read models');
  let drawer;

  onMount(() => {
    const abort = new AbortController();
    fetch('/__preview/architecture', { signal: abort.signal }).then(async response => {
      const result = await response.json();
      if (!response.ok) throw new Error(result.error ?? 'Architecture request failed');
      info = result;
    }).catch(error => {
      if (!abort.signal.aborted) problem = String(error);
    });
    return () => abort.abort();
  });
</script>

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
      {#each ['Read models', 'Aggregates', 'Events', 'Coordination', 'Mark-read flow'] as section}
        <button aria-pressed={selected === section} onclick={() => selected = section}>{section}</button>
      {/each}
    </nav>
    <div class="body">
      {#if selected === 'Read models'}
        {#each info.readModels as model (model.table_name)}
          {@const projection = info.projections.find(item => item.table === model.table_name)}
          <article>
            <h3>{model.model_name}</h3>
            <p>Database table <code>{model.table_name}</code></p>
            {#if projection}
              <p>Projector <code>{projection.name}</code> · {projection.active ? 'Mounted in preview' : 'Available to hosts'}</p>
            {/if}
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
        {/each}
      {:else if selected === 'Aggregates'}
        {#each info.aggregates as aggregate (aggregate.name)}
          <article>
            <h3>{aggregate.name}</h3>
            <p>Event stream type <code>{aggregate.name}</code></p>
            <p><code>{aggregate.source}</code></p>
          </article>
        {/each}
      {:else if selected === 'Events'}
        <p>{info.eventPublication}</p>
        {#each info.aggregates as aggregate (aggregate.name)}
          <article>
            <h3>{aggregate.name}</h3>
            <ul>
              {#each aggregate.events as event (event.name)}
                <li><code>{event.name}</code> · v{event.version}</li>
              {/each}
            </ul>
          </article>
        {/each}
      {:else if selected === 'Coordination'}
        <article>
          <h3>Sagas</h3>
          <p>{info.sagas.join(', ') || 'None declared'}</p>
          <h3>Process managers</h3>
          <p>{info.processManagers.join(', ') || 'None declared'}</p>
        </article>
        {#each info.handlers as handler}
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
    width: min(40rem, 100vw); max-width: none; height: 100dvh; max-height: none;
  }
  dialog::backdrop { background: #16271cb0; }
  header { display: flex; justify-content: space-between; align-items: center; border-bottom: 1px solid #cdd5c2; padding: 1rem 1.2rem; }
  h2 { font: 500 1.65rem Georgia, serif; margin: 0; }
  nav { display: flex; flex-wrap: wrap; gap: .4rem; padding: .8rem 1.2rem; border-bottom: 1px solid #cdd5c2; }
  nav button { font-size: .8rem; }
  button[aria-pressed=true] { background: #dce7cb; border-color: #9eb28b; }
  .body, .message { padding: .75rem 1.2rem; }
  article { padding: .8rem 0; border-bottom: 1px solid #cdd5c2; }
  h3, h4, p, ul { margin: 0 0 .55rem; }
  h3 { font-size: 1rem; }
  li { margin: .35rem 0; }
  p, ul, ol, table { font-size: .85rem; overflow-wrap: anywhere; }
  table { width: 100%; border-collapse: collapse; }
  th, td { border-bottom: 1px solid #dce2d3; text-align: left; padding: .38rem .3rem; }
  th { color: #455943; }
  code { font: .8em ui-monospace, monospace; }
</style>
