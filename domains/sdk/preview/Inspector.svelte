<script>
  let { story, requests, session, connection, pending = [] } = $props();
  let tab = $state('timeline');
  const commands = $derived(requests.filter(item => item.kind === 'command' || item.name?.includes('.')));
  const queries = $derived(requests.filter(item => item.kind === 'query' || item.kind === 'live' || item.name?.startsWith('query') || item.name?.startsWith('live')));
</script>

{#snippet tree(components)}
  <ul>
    {#each components as component}
      <li>
        {#if component.source}
          <details class="component">
            <summary>{component.name}</summary>
            <small>{component.path}</small>
            <pre>{component.source}</pre>
          </details>
        {:else}
          <strong>{component.name}</strong>
          <small>{component.path}</small>
        {/if}
        {#if component.children?.length}
          {@render tree(component.children)}
        {/if}
      </li>
    {/each}
  </ul>
{/snippet}

{#snippet requestList(items, empty)}
  {#if items.length === 0}
    <p>{empty}</p>
  {:else}
    {#each items as request, index (request.id)}
      {@const outcome = request.result?.status ?? (request.result?.errors?.length ? 'GraphQL error'
        : request.status === 0 ? 'Network error' : `HTTP ${request.status}`)}
      <details class="entry" open={index === 0}>
        <summary><span>{request.name}</span> <small class="outcome">{outcome}</small></summary>
        <small>{request.endpoint} · {request.elapsed} ms</small>
        {#if request.document}<pre>{request.document.trim()}</pre>{/if}
        <pre>{JSON.stringify({ variables: request.variables, response: request.result }, null, 2)}</pre>
      </details>
    {/each}
  {/if}
{/snippet}

<section aria-label="Story inspector">
  <header>
    <h2>Inspector</h2>
    <nav aria-label="Inspector panels">
      {#each [['timeline', 'Timeline'], ['commands', 'Commands'], ['queries', 'Queries'], ['session', 'Session'], ['source', 'Source']] as [id, label]}
        <button aria-pressed={tab === id} onclick={() => tab = id}>{label}</button>
      {/each}
    </nav>
  </header>

  {#if tab === 'timeline'}
    {@render requestList(requests, 'Interact with the story to record commands, queries and live updates.')}
  {:else if tab === 'commands'}
    {@render requestList(commands, 'No commands have been sent from this story yet.')}
  {:else if tab === 'queries'}
    {@render requestList(queries, 'No queries or live snapshots yet.')}
  {:else if tab === 'session'}
    <dl>
      <div><dt>User</dt><dd>{session?.displayName ?? '—'} <small>{session?.userId ?? ''}</small></dd></div>
      <div><dt>Status</dt><dd>{session?.status ?? '—'}</dd></div>
      <div><dt>Role</dt><dd>{session?.role ?? '—'}</dd></div>
      <div><dt>Connection</dt><dd>{connection ?? '—'}</dd></div>
      <div><dt>Pending</dt><dd>{pending.length ? pending.join(', ') : 'None'}</dd></div>
    </dl>
  {:else}
    {#if story.components?.length}
      <details open>
        <summary>Components</summary>
        {@render tree(story.components)}
      </details>
    {/if}
    {#if story.operations?.length}
      <details open>
        <summary>GraphQL</summary>
        {#each story.operations as operation (operation.name)}
          <details class="entry">
            <summary>{operation.name}</summary>
            <small>{operation.path}</small>
            <pre>{operation.source.trim()}</pre>
          </details>
        {/each}
      </details>
    {:else if !story.components?.length}
      <p>This story has no component or request metadata.</p>
    {/if}
  {/if}
</section>

<style>
  section { min-width: 0; display: flex; flex-direction: column; background: #12151c; color: #e8edf5; border-left: 1px solid #2a3140; }
  header { padding: .9rem 1rem .4rem; border-bottom: 1px solid #2a3140; }
  h2 { margin: 0 0 .6rem; font: 650 .72rem/1 ui-sans-serif, system-ui, sans-serif; text-transform: uppercase; letter-spacing: .12em; color: #9aa6b8; }
  nav { display: flex; flex-wrap: wrap; gap: .3rem; padding-bottom: .7rem; }
  button { font: 600 .72rem ui-sans-serif, system-ui, sans-serif; color: #c5d0de; background: transparent; border: 1px solid #343c4d; border-radius: 999px; padding: .28rem .6rem; cursor: pointer; }
  button[aria-pressed=true] { background: #f0b429; color: #1a1408; border-color: transparent; }
  details { border-top: 1px solid #2a3140; padding: .6rem 1rem; }
  summary { cursor: pointer; font-size: .84rem; overflow-wrap: anywhere; }
  .component { border: 0; padding: .1rem 0; }
  .entry { margin: .45rem 1rem; padding: .5rem .6rem; border: 1px solid #343c4d; border-radius: .4rem; background: #1a1f2a; }
  .outcome { display: inline; margin-left: .35rem; color: #f0b429; }
  .entry summary, pre { font-family: ui-monospace, SFMono-Regular, monospace; font-size: .74rem; }
  ul { list-style: none; padding: 0 1rem; margin: .55rem 0 0; }
  ul ul { border-left: 1px solid #343c4d; padding-left: .7rem; margin: .35rem 0 .35rem .3rem; }
  li { font-size: .81rem; }
  small { display: block; font: .69rem/1.4 ui-monospace, monospace; color: #9aa6b8; overflow-wrap: anywhere; margin: .15rem 0; }
  pre { margin: .45rem 0 0; padding: .5rem; overflow: auto; background: #0d1016; max-height: 18rem; color: #d7deea; }
  p, dl { color: #9aa6b8; font-size: .8rem; margin: .8rem 1rem; }
  dl { display: grid; gap: .7rem; }
  dt { font-size: .7rem; text-transform: uppercase; letter-spacing: .08em; }
  dd { margin: .15rem 0 0; color: #e8edf5; font-weight: 600; }
  @media (max-width: 1000px) { section { border-left: 0; border-top: 1px solid #2a3140; } }
</style>
