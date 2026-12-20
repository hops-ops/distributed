<script lang="ts">
	import CourseProgressBar from './CourseProgressBar.svelte';
	import LessonCompleteButton from './LessonCompleteButton.svelte';
	import { useDomainStore } from '../runtime/bind.js';
	import type { CourseState } from '../runtime/models.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		course
	}: {
		client?: UiClient;
		course: CourseState;
	} = $props();

	const { live } = useDomainStore<CourseState>(
		() => client,
		'learning',
		() => course
	);
	const headingId = $derived(`dui-course-title-${live.value.courseId}`);
</script>

<section class="dui dui-card dui-stack" aria-labelledby={headingId}>
	<h2 id={headingId}>{live.value.title}</h2>
	<CourseProgressBar course={live.value} />
	{#each live.value.modules as courseModule (courseModule.id)}
		<section class="dui-stack" aria-labelledby="mod-{course.courseId}-{courseModule.id}">
			<h3 id="mod-{course.courseId}-{courseModule.id}">{courseModule.title}</h3>
			<ul class="dui-stack" style="list-style:none;padding:0;margin:0">
				{#each courseModule.lessons as lesson (lesson.id)}
					<li class="dui-row">
						<span>{lesson.title}</span>
						<LessonCompleteButton {client} course={live.value} lessonId={lesson.id} store={live.store} />
					</li>
				{/each}
			</ul>
		</section>
	{/each}
</section>
