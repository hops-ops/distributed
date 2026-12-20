<script lang="ts">
	import { courseProgress } from '../runtime/progress.js';
	import type { CourseState } from '../runtime/models.js';

	let {
		course,
		holder
	}: {
		course: CourseState;
		holder?: string;
	} = $props();

	const progress = $derived(courseProgress(course));
	const earned = $derived(
		course.certificateId !== null || (progress.total > 0 && progress.completed === progress.total)
	);
</script>

<figure class="dui dui-card" aria-label="Certificate">
	{#if earned}
		<strong>Certificate of completion</strong>
		<p>{holder ?? 'Member'} finished {course.title}.</p>
		<p class="dui-muted">{course.certificateId ?? 'pending issue'}</p>
	{:else}
		<strong>Certificate locked</strong>
		<p class="dui-muted">Complete every lesson to earn this badge.</p>
	{/if}
</figure>
