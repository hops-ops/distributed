<script>
  import { provideDistributedUi } from '../runtime/context.ts';
  import '../runtime/styles.css';

  let { client, theme = 'dark', children } = $props();
  provideDistributedUi(client);
</script>

<div class="dui host" data-theme={theme}>
  {@render children()}
</div>

<style>
  .host {
    min-height: 16rem;
    color: var(--dui-text);
    background: var(--dui-bg);
    border-radius: calc(var(--dui-radius) - 2px);
  }
  .host[data-theme='light'] {
    --dui-bg: #f7f4ea;
    --dui-surface: #fffdf6;
    --dui-surface-2: #efe8d6;
    --dui-border: #d5ccb6;
    --dui-text: #241e16;
    --dui-muted: #6d6456;
    --dui-accent: #c98412;
    --dui-accent-2: #1f7a70;
    --dui-danger: #b42318;
    --dui-ok: #2f7d32;
    --dui-shadow: 0 10px 24px rgba(36, 30, 22, 0.08);
    --dui-focus: 0 0 0 3px rgba(201, 132, 18, 0.35);
  }
  .host[data-theme='contrast'] {
    --dui-bg: #000;
    --dui-surface: #000;
    --dui-surface-2: #111;
    --dui-border: #fff;
    --dui-text: #fff;
    --dui-muted: #f2f2f2;
    --dui-accent: #ffe14a;
    --dui-accent-2: #7dfff0;
    --dui-danger: #ff8a8a;
    --dui-ok: #9dff9d;
    --dui-focus: 0 0 0 3px #ffe14a;
  }
</style>
