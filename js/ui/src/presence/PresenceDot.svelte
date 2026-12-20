<script lang="ts">
	import type { PresenceStatus } from '../runtime/models.js';

	let {
		status = 'offline',
		label,
		size = '0.7rem'
	}: {
		status?: PresenceStatus;
		label?: string;
		size?: string;
	} = $props();

	const text = $derived(label ?? status);
</script>

<span
	class="dui dui-dot"
	data-status={status}
	style:width={size}
	style:height={size}
	role="img"
	aria-label={text}
	title={text}
></span>
