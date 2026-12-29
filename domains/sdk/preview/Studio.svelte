<script>
  import { onMount } from 'svelte';
  import Inspector from './Inspector.svelte';
  import Architecture from './Architecture.svelte';
  import Playground from './Playground.svelte';
  import HostFrame from './HostFrame.svelte';
  import { controlWorkbench, createWorkbenchClient, loadWorkbenchState } from './fixture-client.mjs';

  let { title, stories, hasArchitecture, directory, workbench = false } = $props();
  const initial = new URLSearchParams(location.search).get('story');
  let selected = $state(Math.max(0, stories.findIndex(story => story.id === initial)));
  let width = $state('wide');
  let revision = $state(0);
  let requests = $state.raw([]);
  let requestNumber = 0;
  let recipient = $state('');
  let variables = $state.raw(null);
  const changeRecipient = value => { recipient = value; };
  let inspecting = $state(true);
  let theme = $state('dark');
  let actor = $state('alice');
  let scenario = $state('unread');
  let connection = $state('online');
  let mode = $state('fixture');
  let hostState = $state.raw(null);
  let session = $state.raw(null);
  let client = $state.raw(
    workbench
      ? createWorkbenchClient({
          actor,
          onSession: value => session = value,
          onConnection: value => connection = value
        })
      : null
  );
  let story = $derived(stories[Math.max(0, selected)] ?? stories[0]);
  let hostProblem = $state('');
  const playgroundEndpoint = $derived(
    story?.playground?.endpoints?.[recipient] ?? story?.playground?.endpoint
  );
  const playground = $derived(variables && story?.playground ? { ...story.playground, variables } : story?.playground);
  const hosted = $derived(Boolean(workbench && story && !story.operation && !story.live));

  function reset() {
    requests = [];
    recipient = '';
    variables = null;
    revision += 1;
  }

  function select(id) {
    const index = stories.findIndex(candidate => candidate.id === id);
    selected = index < 0 ? 0 : index;
    reset();
  }

  async function applyControl(patch) {
    if (!workbench) return;
    hostProblem = '';
    try {
      hostState = await controlWorkbench(patch);
      actor = hostState.actor;
      scenario = hostState.scenario;
      connection = hostState.connection;
      mode = hostState.mode;
      session = hostState.session;
      reset();
    } catch (error) {
      hostProblem = error.message;
    }
  }

  onMount(() => {
    const restore = () => select(new URLSearchParams(location.search).get('story'));
    window.addEventListener('popstate', restore);
    const record = event => {
      const request = event.detail;
      const storyOperation = story?.operations?.some(operation => operation.name === request.name);
      const playgroundOperation = request.endpoint === playgroundEndpoint && request.name === 'Playground query';
      const workbenchRequest = request.endpoint?.startsWith('/__preview/workbench');
      if (storyOperation || playgroundOperation || workbenchRequest || request.kind) {
        requests = [{ ...request, id: ++requestNumber }, ...requests].slice(0, 24);
      }
    };
    window.addEventListener('distributed:preview-operation', record);
    if (workbench) {
      void loadWorkbenchState().then(state => {
        hostState = state;
        actor = state.actor;
        scenario = state.scenario;
        connection = state.connection;
        mode = state.mode;
        session = state.session;
      }).catch(error => { hostProblem = error.message; });
    }
    return () => {
      client?.close();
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
      {#if directory}<a href={directory}>All packages</a>{:else}<span>Domain workbench</span>{/if}
    </div>
    <span class="title">{title}</span>
  </header>

  {#if story}
    <aside>
      <p class="package">{title}</p>
      <nav aria-label="Stories">
      {#each [
        { label: 'Live workflows', items: stories.filter(item => item.live) },
        { label: 'Components', items: stories.filter(item => !item.live && !item.operation) },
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
          {#if workbench && hostState}
            <label>Scenario
              <select value={scenario} onchange={event => applyControl({ scenario: event.currentTarget.value })}>
                {#each hostState.scenarios as item}
                  <option value={item.id}>{item.name}</option>
                {/each}
              </select>
            </label>
            <label>Actor
              <select value={actor} onchange={event => applyControl({ actor: event.currentTarget.value })}>
                {#each hostState.actors as item}
                  <option value={item.id}>{item.name}</option>
                {/each}
              </select>
            </label>
            <label>Data
              <select value={mode} onchange={event => applyControl({ mode: event.currentTarget.value })}>
                <option value="fixture">Seeded fixtures</option>
                <option value="live" disabled={!hostState.liveAvailable}>Live runtime</option>
              </select>
            </label>
            <label>Connection
              <select value={connection} onchange={event => applyControl({ connection: event.currentTarget.value })}>
                <option value="online">Online</option>
                <option value="reconnecting">Reconnecting</option>
                <option value="offline">Offline</option>
              </select>
            </label>
          {/if}
          <label>Theme
            <select bind:value={theme}>
              <option value="dark">Dark</option>
              <option value="light">Light</option>
              <option value="contrast">Contrast</option>
            </select>
          </label>
          <label>Viewport
            <select bind:value={width}>
              <option value="wide">Flexible</option>
              <option value="tablet">768 px</option>
              <option value="narrow">390 px</option>
            </select>
          </label>
          <button onclick={() => workbench ? applyControl({ reset: true }) : reset()}>Reset story</button>
          {#if playground}<Playground example={playground} endpoint={playgroundEndpoint} />{/if}
          {#if hasArchitecture}
            {#key story.id}<Architecture endpoint={(story.props?.workflow?.endpoint ?? '/__preview') + '/architecture'} />{/key}
          {/if}
          <button aria-expanded={inspecting} onclick={() => inspecting = !inspecting}>Inspector</button>
        </div>
        {#if hostProblem}<p class="problem" role="alert">{hostProblem}</p>{/if}
      </div>
      <div class="workspace" class:inspecting>
        <div class="canvas" data-theme={theme}>
          <div class:narrow={width === 'narrow'} class:tablet={width === 'tablet'} class="viewport" aria-label="Story preview">
            {#key revision + ':' + scenario + ':' + actor + ':' + mode}
              {#if hosted && client}
                <HostFrame {client} {theme}>
                  <story.component {...story.props} />
                </HostFrame>
              {:else if hosted}
                <p>Connecting the fixture host…</p>
              {:else}
                <story.component
                  {...story.props}
                  {...(story.playground?.endpoints ? { onRecipientChange: changeRecipient } : {})}
                  {...(story.props?.workflow ? { onVariablesChange: value => variables = value } : {})}
                />
              {/if}
            {/key}
          </div>
        </div>
        {#if inspecting}
          <Inspector {story} {requests} {session} {connection} />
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
  :global(body) { margin: 0; background: #0d1016; }
  .frame {
    --ink: #e8edf5;
    --muted: #9aa6b8;
    --line: #2a3140;
    --paper: #12151c;
    display: grid;
    grid-template-columns: 15rem minmax(0, 1fr);
    grid-template-rows: auto 1fr;
    min-height: 100vh;
    background: var(--paper);
    color: var(--ink);
    font: 14px/1.5 "Segoe UI", system-ui, sans-serif;
  }
  header {
    display: flex; align-items: center; justify-content: space-between; gap: 1rem;
    grid-column: 1 / -1; padding: .85rem 1.2rem;
    background: #0d1016; color: #f3eef8; border-bottom: 1px solid #2a3140;
  }
  .identity { display: flex; align-items: center; gap: .7rem; font: 650 .72rem ui-sans-serif, system-ui, sans-serif; letter-spacing: .12em; text-transform: uppercase; color: #f0b429; }
  .identity a { color: inherit; text-underline-offset: .2em; }
  .mark { width: .7rem; height: .7rem; background: #f0b429; transform: rotate(45deg); }
  .title { overflow-wrap: anywhere; font-family: ui-monospace, monospace; color: #c5d0de; }
  aside { border-right: 1px solid var(--line); padding: 1.1rem .75rem; background: #10141c; }
  .package { margin: 0 .55rem 1rem; font: 650 .78rem ui-monospace, monospace; color: #f0b429; }
  h2 { font: 650 .68rem ui-sans-serif, system-ui, sans-serif; letter-spacing: .12em; text-transform: uppercase; margin: 0 .55rem .55rem; color: var(--muted); }
  nav { display: grid; gap: .2rem; }
  nav h2 { margin-top: 1rem; }
  nav h2:first-child { margin-top: 0; }
  nav a { display: block; padding: .5rem .65rem; color: inherit; text-decoration: none; border: 1px solid transparent; border-radius: .4rem; }
  nav a:hover, nav a[aria-current] { background: #1c2230; border-color: #343c4d; }
  main { min-width: 0; display: grid; grid-template-rows: auto 1fr; }
  .toolbar { display: flex; align-items: end; justify-content: space-between; flex-wrap: wrap; gap: 1rem; padding: 1rem 1.2rem; border-bottom: 1px solid var(--line); }
  h1 { font: 650 1.45rem/1.15 "Segoe UI", system-ui, sans-serif; margin: 0; }
  p { margin: .4rem 0 0; color: var(--muted); font-size: .86rem; }
  .controls, label { display: flex; align-items: center; gap: .45rem; flex-wrap: wrap; font-size: .75rem; color: var(--muted); }
  select, button, .controls :global(button) { font: inherit; color: var(--ink); background: #1a1f2a; border: 1px solid #343c4d; padding: .38rem .55rem; border-radius: .35rem; }
  .problem { color: #ff8a8a; margin: .4rem 0 0; }
  button { cursor: pointer; }
  :is(a, button, select):focus-visible { outline: 2px solid #f0b429; outline-offset: 2px; }
  .workspace { display: grid; min-width: 0; grid-template-columns: minmax(0, 1fr); }
  .workspace.inspecting { grid-template-columns: minmax(0, 1fr) minmax(18rem, 28%); }
  @media (max-width: 1100px) { .workspace.inspecting { grid-template-columns: minmax(0, 1fr); } }
  .canvas {
    padding: clamp(.8rem, 3vw, 2rem);
    background: radial-gradient(#2a3140 1px, transparent 1px) #0f131a;
    background-size: 18px 18px;
  }
  .canvas[data-theme='light'] { background: radial-gradient(#d9d1bf 1px, transparent 1px) #efe8d8; background-size: 18px 18px; }
  .viewport {
    box-sizing: border-box; width: 100%; max-width: 72rem; min-height: 22rem; margin-inline: auto;
    padding: clamp(.75rem, 2.5vw, 1.4rem); border: 1px solid #343c4d; border-radius: .6rem;
    background: #14111a; box-shadow: 0 18px 40px #0006; overflow-wrap: anywhere;
  }
  .canvas[data-theme='light'] .viewport { background: #f7f4ea; border-color: #d5ccb6; }
  .canvas[data-theme='contrast'] .viewport { background: #000; border-color: #fff; }
  .viewport.narrow { max-width: 390px; }
  .viewport.tablet { max-width: 768px; }
  .empty { padding: 2rem; grid-column: 1 / -1; }
  @media (max-width: 720px) {
    .frame { grid-template-columns: minmax(0, 1fr); grid-template-rows: auto auto 1fr; }
    aside { padding: .7rem; border-right: 0; border-bottom: 1px solid var(--line); }
    h2 { margin-bottom: .45rem; }
    nav { display: flex; flex-wrap: wrap; }
  }
</style>
