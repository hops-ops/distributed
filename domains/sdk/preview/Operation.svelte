<script>
  let { source, command } = $props();
</script>

{#if command}
  <p>Command <code>{command}</code></p>
{/if}
<pre aria-label="GraphQL document"><code>{source.trim()}</code></pre>

<style>
  p { font-size: .85rem; }
  pre {
    margin: 0; padding: 1rem; overflow: auto; border: 1px solid #c8d2bc;
    border-radius: .35rem; background: #f5f5e9; color: #25332a;
  }
</style>
