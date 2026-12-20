<script lang="ts">
	let {
		days,
		activeToday = false
	}: {
		days: number;
		activeToday?: boolean;
	} = $props();
</script>

<p class="dui dui-card" aria-label="Daily streak">
	<strong>{days}-day streak</strong>
	<span class="dui-muted">{activeToday ? 'Counted today' : 'Play today to keep it'}</span>
</p>
