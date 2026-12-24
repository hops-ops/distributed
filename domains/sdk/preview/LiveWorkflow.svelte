<script>
  import { onMount } from 'svelte';
  import { createUiCommandId } from '../runtime/ids.ts';
  import { runPreviewOperation } from './client.mjs';

  let { workflow, read, write, View = null, onVariablesChange } = $props();
  const key = 'distributed-preview:' + workflow.package + ':' + (workflow.id ?? 'live');
  const endpoint = workflow.endpoint ?? '/__preview';
  const previousValue = () => sessionStorage.getItem(key) ?? workflow.value;
  let value = $state(previousValue());
  let rows = $state.raw([]);
  let working = $state(false);
  let status = $state('');
  let problem = $state('');
  const abort = new AbortController();
  let currentInput = previousValue();

  function readVariables(input) {
    return Object.fromEntries(Object.entries(workflow.variables ?? {})
      .map(([name, preset]) => [name, preset === '$value' ? input : preset]));
  }

  async function load(input, trace = true) {
    const requests = [runPreviewOperation(endpoint + '/playground', read, readVariables(input), { trace, signal: abort.signal })];
    for (const operation of workflow.reads ?? []) {
      requests.push(runPreviewOperation(endpoint + '/playground', operation, {}, { trace, signal: abort.signal }));
    }
    const data = Object.assign({}, ...await Promise.all(requests));
    const result = data[workflow.result];
    const rows = Array.isArray(result) ? result : result == null ? [] : [result];
    return workflow.join ? rows.map(row => ({
      ...row,
      ...Object.fromEntries(Object.entries(workflow.join).map(([key, table]) => [key, data[table] ?? []]))
    })) : rows;
  }

  onMount(() => {
    onVariablesChange?.(readVariables(previousValue()));
    let timer;
    let first = true;
    async function refresh() {
      try {
        if (!working) {
          const input = currentInput;
          const result = await load(input, first);
          if (!abort.signal.aborted && !working && input === currentInput && JSON.stringify(rows) !== JSON.stringify(result)) rows = result;
        }
      } catch (error) {
        if (!abort.signal.aborted && first) problem = error.message;
      } finally {
        first = false;
        if (!abort.signal.aborted) timer = setTimeout(refresh, 800);
      }
    }
    void refresh();
    return () => { clearTimeout(timer); abort.abort(); };
  });

  async function submit(event) {
    event.preventDefault();
    try { await apply(value); } catch { /* The workflow displays the rejection. */ }
  }

  async function apply(raw, commandId = createUiCommandId(), action, actor = 'alice', payload) {
    if (working) throw new Error('The previous command is still running');
    const input = raw.trim();
    if (!input) return;
    working = true;
    problem = '';
    status = 'Sending command…';
    try {
      const prior = JSON.stringify(await load(input, false));
      const operation = action && workflow.actions?.[action] ? workflow.actions[action] : write;
      const commandInput = operation.input ?? workflow.input;
      await runPreviewOperation(endpoint + '/graphql' + (actor === 'alice' ? '' : '/' + actor), operation, {
        commandId,
        input: payload ?? (commandInput
          ? Object.fromEntries(Object.entries(commandInput).map(([name, preset]) => [name, preset === '$value' ? input : preset === '$commandId' ? commandId : preset]))
          : { value: input, ...(action ? { action } : {}) })
      }, { signal: abort.signal });
      sessionStorage.setItem(key, input);
      currentInput = input;
      onVariablesChange?.(readVariables(input));
      status = 'Waiting for the read model…';
      for (let attempt = 0; attempt < 32 && !abort.signal.aborted; attempt++) {
        const candidate = await load(input, false);
        if (candidate.length && JSON.stringify(candidate) !== prior) {
          rows = await load(input);
          status = 'Projected update';
          return;
        }
        await new Promise(resolve => setTimeout(resolve, 125));
      }
      if (!abort.signal.aborted) {
        rows = await load(input);
        status = 'Command accepted. The read result is unchanged.';
      }
    } catch (error) {
      if (!abort.signal.aborted) {
        status = '';
        problem = error.message;
      }
      throw error;
    } finally {
      working = false;
    }
  }

  function format(value, field) {
    if (Array.isArray(value)) return value.length ? value.map(format).join(', ') : 'None';
    if (value && typeof value === 'object') return JSON.stringify(value);
    if (typeof value === 'boolean' || (value != null && workflow.booleanFields?.includes(field))) {
      return value ? 'Yes' : 'No';
    }
    return value ?? '—';
  }
</script>

<div class="workbench" role="region" aria-label="Live workflow">
  <div class="action">
    {#if workflow.componentAction && View}
      <View {rows} {apply} />
    {:else}
      <form onsubmit={submit}>
        <label for="workflow-value">{workflow.label}</label>
        <div class="controls">
          <input id="workflow-value" bind:value required maxlength="160" disabled={working} autocomplete="off" />
          <button disabled={working}>{workflow.action}</button>
        </div>
      </form>
    {/if}
    {#if status}<p class="status" role="status">{status}</p>{/if}
    {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  </div>

  <section aria-label={workflow.resultLabel}>
    <h2>{workflow.resultLabel}</h2>
    {#if View && !workflow.componentAction}
      {#key rows}
        <div class="package-view"><View {rows} {apply} /></div>
      {/key}
    {/if}
    <div class="results" role="region" aria-label="Read-model results">
      {#each rows as row}
        <dl>
          {#each Object.entries(workflow.fields) as [field, label]}
            <div><dt>{label}</dt><dd>{format(row[field], field)}</dd></div>
          {/each}
        </dl>
      {:else}
        <p class="empty">{workflow.empty ?? 'Run the action to see the projected row here.'}</p>
      {/each}
    </div>
  </section>
</div>

<style>
  .workbench {
    padding: clamp(.8rem, 2.5vw, 1.5rem);
    color: #25332a;
    --dui-bg: #fffef6;
    --dui-surface: #f5f6ed;
    --dui-surface-2: #e6edda;
    --dui-text: #25332a;
    --dui-muted: #526052;
    --dui-border: #c7d0b9;
    --dui-accent: #bed49e;
    --dui-danger: #9a382d;
    --dui-ok: #577f42;
    --dui-focus: 0 0 0 3px #b4c99c;
    --dui-radius: .55rem;
    --dui-font: Verdana, sans-serif;
    --commerce-bg: #f5f6ed;
    --commerce-border: #c7d0b9;
    --commerce-accent: #31543b;
    --commerce-radius: .55rem;
  }
  .action { padding-bottom: 1.5rem; border-bottom: 1px solid #d0d5c6; }
  label { display: block; font-weight: 600; margin-bottom: .5rem; }
  .controls { display: flex; align-items: stretch; flex-wrap: wrap; gap: .6rem; }
  input, button { font: inherit; border-radius: .25rem; padding: .55rem .75rem; }
  input { flex: 1 1 12rem; min-width: 0; border: 1px solid #98a592; color: inherit; background: #fffef6; }
  button { border: 1px solid #234c31; background: #234c31; color: #fffef6; cursor: pointer; font-weight: 600; }
  button:disabled { opacity: .65; cursor: progress; }
  :is(button, input):focus-visible { outline: 2px solid #416b39; outline-offset: 2px; }
  h2 { margin: 1.25rem 0 .8rem; font: 500 1.4rem/1.15 Georgia, serif; }
  p { font-size: .85rem; margin: .65rem 0 0; }
  .status { color: #365443; }
  .problem { color: #972d26; }
  .empty { color: #526052; }
  .package-view { margin-bottom: .85rem; }
  dl { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 8rem), 1fr)); gap: .8rem; margin: .5rem 0; padding: .8rem; border: 1px solid #d0d5c6; background: #edf0e2; border-radius: .35rem; }
  dt { color: #526052; font-size: .75rem; }
  dd { margin: .1rem 0 0; font-weight: 600; overflow-wrap: anywhere; }
</style>
