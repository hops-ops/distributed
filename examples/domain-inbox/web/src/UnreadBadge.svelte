<script lang="ts">
  let { count = 0 }: { count?: number } = $props();
</script>

<span class="dui-badge" aria-label="{count} unread">{count}</span>
