<script>
  let { story, requests } = $props();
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

<section aria-label="Story inspector">
  <h2>Inspector</h2>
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
  {/if}
  {#if story.operations?.length || story.playground}
    <details open>
      <summary>Requests</summary>
      {#if requests.length === 0}
        <p>Waiting for the story’s first request.</p>
      {:else}
        {#each requests as request, index (request.id)}
          {@const outcome = request.result?.errors?.length ? 'GraphQL error'
            : request.status === 0 ? 'Network error' : `HTTP ${request.status}`}
          <details class="entry" open={index === 0}>
            <summary><span>{request.name}</span> <small class="outcome">{outcome}</small></summary>
            <small>{request.endpoint} · {request.elapsed} ms</small>
            <pre>{request.document.trim()}</pre>
            <pre>{JSON.stringify({ variables: request.variables, response: request.result }, null, 2)}</pre>
          </details>
        {/each}
      {/if}
    </details>
  {:else if !story.components?.length}
    <p>This story has no component or request metadata.</p>
  {/if}
</section>

<style>
  section { min-width: 0; padding: 1rem; background: #edf0e2; border-left: 1px solid #d0d5c6; }
  h2 { margin: 0 0 .6rem; font: 600 .8rem ui-monospace, monospace; text-transform: uppercase; letter-spacing: .09em; }
  details { border-top: 1px solid #cdd5c2; padding: .6rem 0; }
  summary { cursor: pointer; font-size: .84rem; overflow-wrap: anywhere; }
  .component { border: 0; padding: .1rem 0; }
  .entry { margin-top: .45rem; padding: .45rem .55rem; border: 1px solid #cdd5c2; border-radius: .25rem; background: #f6f6eb; }
  .outcome { display: inline; margin-left: .35rem; }
  .entry summary, pre { font-family: ui-monospace, monospace; font-size: .75rem; }
  ul { list-style: none; padding: 0; margin: .55rem 0 0; }
  ul ul { border-left: 1px solid #b3c2a5; padding-left: .7rem; margin: .35rem 0 .35rem .3rem; }
  li { font-size: .81rem; }
  small { display: block; font: .69rem/1.4 ui-monospace, monospace; color: #526052; overflow-wrap: anywhere; margin: .15rem 0; }
  pre { margin: .45rem 0 0; padding: .5rem; overflow: auto; background: #e7ebdc; max-height: 18rem; }
  p { color: #526052; font-size: .8rem; margin: .4rem 0 0; }
  @media (max-width: 1000px) { section { border-left: 0; border-top: 1px solid #d0d5c6; } }
</style>
