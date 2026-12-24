<script lang="ts">
	let {
		points,
		level
	}: {
		points: number;
		level: number;
	} = $props();
</script>

<p class="dui dui-card dui-row" aria-label="Points and level">
	<strong>Level {level}</strong>
	<span class="dui-muted">{points} pts</span>
</p>
