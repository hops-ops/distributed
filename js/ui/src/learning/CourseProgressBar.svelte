<script lang="ts">
	import { courseProgress } from '../runtime/progress.js';
	import type { CourseState } from '../runtime/models.js';

	let {
		course,
		label
	}: {
		course: CourseState;
		label?: string;
	} = $props();

	const progress = $derived(courseProgress(course));
	const text = $derived(label ?? `${course.title} progress`);
</script>

<div class="dui dui-stack">
	<div class="dui-row">
		<span>{text}</span>
		<span class="dui-muted">{progress.completed}/{progress.total}</span>
	</div>
	<div
		class="dui-progress"
		role="progressbar"
		aria-label={text}
		aria-valuemin={0}
		aria-valuemax={100}
		aria-valuenow={progress.percent}
	>
		<span style:width="{progress.percent}%"></span>
	</div>
</div>
