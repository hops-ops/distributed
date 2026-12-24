<script>
  import { onMount } from 'svelte';
  import Inspector from './Inspector.svelte';
  import Architecture from './Architecture.svelte';
  import Playground from './Playground.svelte';

  let { title, stories, hasArchitecture, directory } = $props();
  const initial = new URLSearchParams(location.search).get('story');
  let selected = $state(stories.findIndex(story => story.id === initial));
  let width = $state('wide');
  let revision = $state(0);
  let requests = $state.raw([]);
  let requestNumber = 0;
  let recipient = $state('');
  let variables = $state.raw(null);
  const changeRecipient = value => { recipient = value; };
  let inspecting = $state(true);
  let story = $derived(stories[Math.max(0, selected)]);
  const playgroundEndpoint = $derived(
    story?.playground?.endpoints?.[recipient] ?? story?.playground?.endpoint
  );
  const playground = $derived(variables && story?.playground ? { ...story.playground, variables } : story?.playground);

  function reset() {
    requests = [];
    recipient = '';
    variables = null;
    revision += 1;
  }

  function select(id) {
    selected = stories.findIndex(candidate => candidate.id === id);
    reset();
  }

  onMount(() => {
    const restore = () => select(new URLSearchParams(location.search).get('story'));
    window.addEventListener('popstate', restore);
    const record = event => {
      const request = event.detail;
      const storyOperation = story?.operations?.some(operation => operation.name === request.name);
      const playgroundOperation = request.endpoint === playgroundEndpoint && request.name === 'Playground query';
      if (storyOperation || playgroundOperation) {
        requests = [{ ...request, id: ++requestNumber }, ...requests].slice(0, 12);
      }
    };
    window.addEventListener('distributed:preview-operation', record);
    return () => {
      window.removeEventListener('distributed:preview-operation', record);
      window.removeEventListener('popstate', restore);
    };
  });

  function navigate(event, id) {
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    if (story.id === id) return;
    history.pushState(null, '', `?story=${encodeURIComponent(id)}`);
    select(id);
  }
</script>

<div class="frame">
  <header>
    <div class="identity">
      <span class="mark" aria-hidden="true"></span>
      {#if directory}<a href={directory}>All packages</a>{:else}<span>Package preview</span>{/if}
    </div>
    <span class="title">{title}</span>
  </header>

  {#if story}
    <aside>
      <nav aria-label="Stories">
      {#each [
        { label: 'Live workflows', items: stories.filter(item => item.live) },
        { label: 'Component stories', items: stories.filter(item => !item.live && !item.operation) },
        { label: 'GraphQL operations', items: stories.filter(item => item.operation) }
      ] as group}
        {#if group.items.length}
          <h2>{group.label}</h2>
          {#each group.items as candidate (candidate.id)}
            <a href="?story={encodeURIComponent(candidate.id)}" aria-current={story === candidate ? 'page' : undefined}
              onclick={event => navigate(event, candidate.id)}>{candidate.name}</a>
          {/each}
        {/if}
      {/each}
      </nav>
    </aside>

    <main>
      <div class="toolbar">
        <div>
          <h1>{story.name}</h1>
          {#if story.description}<p>{story.description}</p>{/if}
        </div>
        <div class="controls">
          <label>Viewport
            <select bind:value={width}>
              <option value="wide">Flexible</option>
              <option value="narrow">390 px</option>
            </select>
          </label>
          <button onclick={reset}>Reset story</button>
          {#if playground}<Playground example={playground} endpoint={playgroundEndpoint} />{/if}
          {#if hasArchitecture}
            {#key story.id}<Architecture endpoint={(story.props?.workflow?.endpoint ?? '/__preview') + '/architecture'} />{/key}
          {/if}
          <button aria-expanded={inspecting} onclick={() => inspecting = !inspecting}>Inspector</button>
        </div>
      </div>
      <div class="workspace" class:inspecting>
        <div class="canvas">
          <div class:narrow={width === 'narrow'} class="viewport" aria-label="Story preview">
            {#key revision}
              <story.component
                {...story.props}
                {...(story.playground?.endpoints ? { onRecipientChange: changeRecipient } : {})}
                {...(story.props?.workflow ? { onVariablesChange: value => variables = value } : {})}
              />
            {/key}
          </div>
        </div>
        {#if inspecting}
          <Inspector {story} {requests} />
        {/if}
      </div>
    </main>
  {:else}
    <main class="empty">
      <div class="toolbar">
        <div>
          <h1>{title}</h1>
          <p>{hasArchitecture ? 'This package provides Rust code for host applications.' : 'Add a story to preview this package.'}</p>
        </div>
        {#if hasArchitecture}<Architecture />{/if}
      </div>
    </main>
  {/if}
</div>

<style>
  :global(body) { margin: 0; }
  .frame {
    --ink: #25332a;
    --muted: #586359;
    --line: #d0d5c6;
    --paper: #f6f6eb;
    display: grid;
    grid-template-columns: 14rem minmax(0, 1fr);
    grid-template-rows: auto 1fr;
    min-height: 100vh;
    background: var(--paper);
    color: var(--ink);
    font: 15px/1.5 Verdana, sans-serif;
  }
  header {
    display: flex; align-items: center; justify-content: space-between; gap: 1rem;
    grid-column: 1 / -1; padding: 1rem clamp(1rem, 3vw, 2.5rem);
    background: #203529; color: #f5f5e8; border-bottom: 3px solid #a9c67b;
  }
  .identity { display: flex; align-items: center; gap: .7rem; font: 600 .8rem ui-monospace, monospace; letter-spacing: .07em; text-transform: uppercase; }
  .identity a { color: inherit; text-underline-offset: .2em; }
  .mark { width: .75rem; height: .75rem; background: #ccdf9f; transform: rotate(45deg); }
  .title { overflow-wrap: anywhere; font-family: ui-monospace, monospace; color: #dbe8cf; }
  aside { border-right: 1px solid var(--line); padding: 1.5rem .8rem; background: #edf0e2; }
  h2 { font: 600 .75rem ui-monospace, monospace; letter-spacing: .09em; text-transform: uppercase; margin: 0 .7rem .75rem; color: var(--muted); }
  nav { display: grid; gap: .3rem; }
  nav h2 { margin-top: 1rem; }
  nav h2:first-child { margin-top: 0; }
  nav a { display: block; padding: .55rem .7rem; color: inherit; text-decoration: none; border: 1px solid transparent; border-radius: .3rem; }
  nav a:hover, nav a[aria-current] { background: #dce7cb; border-color: #c7d6b6; }
  main { min-width: 0; display: grid; grid-template-rows: auto 1fr; }
  .toolbar { display: flex; align-items: end; justify-content: space-between; flex-wrap: wrap; gap: 1rem; padding: 1.4rem clamp(1rem, 3vw, 2.5rem); border-bottom: 1px solid var(--line); }
  h1 { font: 500 clamp(1.7rem, 3vw, 2.5rem)/1.1 Georgia, serif; margin: 0; }
  p { margin: .5rem 0 0; color: var(--muted); font-size: .86rem; }
  .controls, label { display: flex; align-items: center; gap: .55rem; flex-wrap: wrap; font-size: .77rem; }
  select, button { font: inherit; color: inherit; background: #fffef6; border: 1px solid #a6b19e; padding: .4rem .55rem; border-radius: .25rem; }
  button { cursor: pointer; }
  :is(a, button, select):focus-visible { outline: 2px solid #3f6b30; outline-offset: 2px; }
  .workspace { display: grid; min-width: 0; grid-template-columns: minmax(0, 1fr); }
  .workspace.inspecting { grid-template-columns: minmax(0, 1fr) minmax(17rem, 26%); }
  @media (max-width: 1000px) { .workspace.inspecting { grid-template-columns: minmax(0, 1fr); } }
  .canvas {
    padding: clamp(.8rem, 4vw, 3rem);
    background: radial-gradient(#acb89d 1px, transparent 1px) #e4ead9;
    background-size: 16px 16px;
  }
  .viewport {
    box-sizing: border-box; width: 100%; max-width: 70rem; min-height: 19rem; margin-inline: auto;
    padding: clamp(.75rem, 3vw, 2rem); border: 1px solid #a8b29c; border-radius: .4rem;
    background: #fffef6; box-shadow: 0 12px 24px #20352913; overflow-wrap: anywhere;
  }
  .viewport.narrow { max-width: 390px; }
  .empty { padding: 2rem; grid-column: 1 / -1; }
  @media (max-width: 650px) {
    .frame { grid-template-columns: minmax(0, 1fr); grid-template-rows: auto auto 1fr; }
    aside { padding: .7rem; border-right: 0; border-bottom: 1px solid var(--line); }
    h2 { margin-bottom: .45rem; }
    nav { display: flex; flex-wrap: wrap; }
  }
</style>
